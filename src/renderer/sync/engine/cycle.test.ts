import { describe, expect, it, vi } from 'vitest';

import {
  SyncGenerationCycleLane,
  SyncSnapshotCaptureError,
  type DurableCycleOperations,
  type ProviderCycleOperations,
} from './cycle';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((next) => {
    resolve = next;
  });
  return { promise, resolve };
}

function provider(): ProviderCycleOperations {
  return {
    pull: async () => ({ objectCount: 1 }),
    publishBlobs: async () => ({ objectCount: 0 }),
    publishSegments: async () => ({ objectCount: 1 }),
  };
}

function durable(overrides: Partial<DurableCycleOperations> = {}): DurableCycleOperations {
  return {
    prepare: async () => undefined,
    ingest: async () => undefined,
    apply: async () => undefined,
    checkpoint: async () => false,
    inspectPending: async () => ({
      hasPending: false,
      hasGap: false,
      hasConflict: false,
      hasQuarantine: false,
    }),
    ...overrides,
  };
}

describe('SyncGenerationCycleLane', () => {
  it('runs the provider-neutral lanes in order and reports true convergence', async () => {
    const phases: string[] = [];
    let now = 1_000;
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable(),
      provider: {
        pull: async () => ({ objectCount: 2 }),
        publishBlobs: async () => ({ objectCount: 1 }),
        publishSegments: async () => ({ objectCount: 1 }),
      },
      clock: { nowMs: () => ++now },
      onPhaseChange: (phase) => phases.push(phase),
    });
    const result = await lane.run(new AbortController().signal);
    expect(result).toEqual({
      pulledObjects: 2,
      publishedBlobs: 1,
      publishedSegments: 1,
      checkpointCreated: false,
      converged: true,
      requiresRepull: true,
    });
    expect(phases).toEqual([
      'preparing',
      'pulling',
      'ingesting',
      'applying',
      'publishing-blobs',
      'publishing-segments',
      'checkpointing',
      'idle',
    ]);
    expect(lane.status.lastPullSuccessAtMs).not.toBeNull();
    expect(lane.status.lastPublishSuccessAtMs).not.toBeNull();
    expect(lane.status.lastConvergedAtMs).not.toBeNull();
  });

  it('enforces per-SyncGeneration single flight even when invoked outside the scheduler', async () => {
    const gate = deferred<void>();
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable({ prepare: () => gate.promise }),
      provider: {
        pull: async () => ({ objectCount: 0 }),
        publishBlobs: async () => ({ objectCount: 0 }),
        publishSegments: async () => ({ objectCount: 0 }),
      },
      clock: { nowMs: () => 0 },
    });
    const running = lane.run(new AbortController().signal);
    await expect(lane.run(new AbortController().signal)).rejects.toThrow('active sync cycle');
    gate.resolve();
    await running;
  });

  it('returns to idle and preserves the exact failed phase', async () => {
    const failure = new Error('provider unavailable');
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable(),
      provider: {
        pull: async () => {
          throw failure;
        },
        publishBlobs: vi.fn(),
        publishSegments: vi.fn(),
      },
      clock: { nowMs: () => 0 },
    });
    await expect(lane.run(new AbortController().signal)).rejects.toBe(failure);
    expect(lane.status).toMatchObject({
      phase: 'idle',
      lastOutcome: 'failed',
      lastFailedPhase: 'pulling',
      lastError: failure,
    });
  });

  it('keeps a successful cycle when only the checkpoint capture fails, until a checkpoint is created', async () => {
    const capture = new SyncSnapshotCaptureError(new Error('order authority is missing'));
    const checkpoint = vi
      .fn<DurableCycleOperations['checkpoint']>()
      .mockRejectedValueOnce(capture)
      .mockRejectedValueOnce(capture)
      .mockResolvedValueOnce(false)
      .mockResolvedValueOnce(true);
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable({ checkpoint }),
      provider: provider(),
      clock: { nowMs: () => 5 },
    });

    const first = await lane.run(new AbortController().signal);
    expect(first).toEqual({
      pulledObjects: 1,
      publishedBlobs: 0,
      publishedSegments: 1,
      checkpointCreated: false,
      converged: true,
      requiresRepull: true,
    });
    expect(lane.status).toMatchObject({
      lastOutcome: 'success',
      lastError: null,
      lastFailedPhase: null,
      lastPullSuccessAtMs: 5,
      lastPublishSuccessAtMs: 5,
      lastConvergedAtMs: 5,
      lastCheckpointError: capture,
      checkpointFailures: 1,
    });

    await lane.run(new AbortController().signal);
    expect(lane.status).toMatchObject({ lastOutcome: 'success', checkpointFailures: 2 });
    // A checkpoint that is not due proves nothing either way.
    await lane.run(new AbortController().signal);
    expect(lane.status).toMatchObject({ lastCheckpointError: capture, checkpointFailures: 2 });
    const created = await lane.run(new AbortController().signal);
    expect(created.checkpointCreated).toBe(true);
    expect(lane.status).toMatchObject({ lastOutcome: 'success', lastCheckpointError: null, checkpointFailures: 0 });
  });

  it('still fails the cycle at checkpointing for anything but a capture failure', async () => {
    const failure = new Error('checkpoint upload unavailable');
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable({
        checkpoint: async () => {
          throw failure;
        },
      }),
      provider: provider(),
      clock: { nowMs: () => 0 },
    });
    await expect(lane.run(new AbortController().signal)).rejects.toBe(failure);
    expect(lane.status).toMatchObject({
      lastOutcome: 'failed',
      lastFailedPhase: 'checkpointing',
      lastError: failure,
      lastCheckpointError: null,
      checkpointFailures: 0,
    });
  });

  it('reports a capture failure met while cancelling as a cancelled cycle', async () => {
    const controller = new AbortController();
    const capture = new SyncSnapshotCaptureError(new Error('order authority is missing'));
    const lane = new SyncGenerationCycleLane({
      syncGenerationId: 'sync-generation-a',
      durable: durable({
        checkpoint: async () => {
          controller.abort();
          throw capture;
        },
      }),
      provider: provider(),
      clock: { nowMs: () => 0 },
    });
    await expect(lane.run(controller.signal)).rejects.toBe(capture);
    expect(lane.status).toMatchObject({ lastOutcome: 'cancelled', lastFailedPhase: 'checkpointing' });
  });
});
