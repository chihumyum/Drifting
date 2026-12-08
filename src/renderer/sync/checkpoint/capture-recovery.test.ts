import { describe, expect, it, vi } from 'vitest';

import { SyncSnapshotCaptureError } from '../engine/cycle';
import { withCheckpointCaptureRecovery, type CheckpointCaptureRecovery } from './capture-recovery';
import { NormalizedOrderAuthorityMissingError } from './domain-catalog';

function recovery(repair: () => Promise<number> = async () => 1) {
  return {
    repairOrderAuthority: vi.fn<CheckpointCaptureRecovery['repairOrderAuthority']>(repair),
    report: vi.fn<CheckpointCaptureRecovery['report']>(),
  };
}

function failingHook(error: unknown) {
  return {
    captureIfDue: async (): Promise<boolean> => {
      throw error;
    },
  };
}

const input = () => ({ syncGenerationId: 'sync-generation-a', signal: new AbortController().signal });
const missing = () => new NormalizedOrderAuthorityMissingError('library-item', 'material-a', 'project-a');

describe('checkpoint capture recovery', () => {
  it('repairs a missing order before reporting, and still hands the failure to the lane', async () => {
    const capture = new SyncSnapshotCaptureError(missing());
    const ports = recovery(async () => 3);
    const hook = withCheckpointCaptureRecovery(failingHook(capture), ports);

    await expect(hook.captureIfDue(input())).rejects.toBe(capture);
    expect(ports.repairOrderAuthority).toHaveBeenCalledOnce();
    expect(ports.report).toHaveBeenCalledExactlyOnceWith({ error: capture, repair: { placed: 3 } });
  });

  it('reports a repair that failed, alongside the capture failure', async () => {
    const capture = new SyncSnapshotCaptureError(missing());
    const failed = new Error('synthetic write failure');
    const ports = recovery(async () => {
      throw failed;
    });

    await expect(withCheckpointCaptureRecovery(failingHook(capture), ports).captureIfDue(input())).rejects.toBe(capture);
    expect(ports.report).toHaveBeenCalledExactlyOnceWith({ error: capture, repair: { failed } });
  });

  it('reports other capture failures without a repair', async () => {
    const capture = new SyncSnapshotCaptureError(new Error('synthetic asset source is unreadable'));
    const ports = recovery();

    await expect(withCheckpointCaptureRecovery(failingHook(capture), ports).captureIfDue(input())).rejects.toBe(capture);
    expect(ports.repairOrderAuthority).not.toHaveBeenCalled();
    expect(ports.report).toHaveBeenCalledExactlyOnceWith({ error: capture, repair: null });
  });

  it('leaves provider failures, cancellation and successful captures alone', async () => {
    const ports = recovery();
    const upload = new Error('synthetic upload failure');
    await expect(withCheckpointCaptureRecovery(failingHook(upload), ports).captureIfDue(input())).rejects.toBe(upload);

    const controller = new AbortController();
    controller.abort();
    const capture = new SyncSnapshotCaptureError(missing());
    await expect(
      withCheckpointCaptureRecovery(failingHook(capture), ports).captureIfDue({
        syncGenerationId: 'sync-generation-a',
        signal: controller.signal,
      }),
    ).rejects.toBe(capture);

    const passing = withCheckpointCaptureRecovery({ captureIfDue: async () => true }, ports);
    await expect(passing.captureIfDue(input())).resolves.toBe(true);
    expect(ports.repairOrderAuthority).not.toHaveBeenCalled();
    expect(ports.report).not.toHaveBeenCalled();
  });
});
