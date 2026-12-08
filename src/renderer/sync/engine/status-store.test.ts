import { describe, expect, it } from 'vitest';

import { SyncSnapshotCaptureError, type SyncGenerationCycleStatus } from './cycle';
import { SyncEngineStatusStore } from './status-store';

function laneStatus(overrides: Partial<SyncGenerationCycleStatus> = {}): SyncGenerationCycleStatus {
  return {
    phase: 'idle',
    cycleNumber: 4,
    lastPullSuccessAtMs: 1,
    lastPublishSuccessAtMs: 1,
    lastConvergedAtMs: 1,
    lastOutcome: 'success',
    lastFailedPhase: null,
    lastError: null,
    ...overrides,
  };
}

const pending = {
  pendingChangeSets: 0,
  pendingSegments: 0,
  pendingTransfers: 0,
  openGaps: 0,
  openConflicts: 0,
  quarantinedObjects: 0,
};

describe('SyncEngineStatusStore', () => {
  it('keeps a failing checkpoint visible beside a successful cycle', () => {
    const store = new SyncEngineStatusStore();
    const missing = Object.assign(new Error('order authority is missing'), { code: 'ORDER_AUTHORITY_MISSING' });
    store.updateCycle('generation-a', laneStatus({
      lastCheckpointError: new SyncSnapshotCaptureError(missing),
      checkpointFailures: 2,
    }));
    store.updatePending('generation-a', pending);

    expect(store.getSyncGeneration('generation-a')).toMatchObject({
      lastOutcome: 'success',
      lastErrorCode: null,
      checkpointErrorCode: 'ORDER_AUTHORITY_MISSING',
      checkpointFailures: 2,
    });

    store.updateCycle('generation-b', laneStatus({
      lastCheckpointError: new SyncSnapshotCaptureError(new Error('synthetic unreadable source')),
      checkpointFailures: 1,
    }));
    expect(store.getSyncGeneration('generation-b')?.checkpointErrorCode).toBe('SNAPSHOT_CAPTURE_FAILED');

    store.updateCycle('generation-a', laneStatus({ lastCheckpointError: null, checkpointFailures: 0 }));
    expect(store.getSyncGeneration('generation-a')).toMatchObject({ checkpointErrorCode: null, checkpointFailures: 0 });
  });
});
