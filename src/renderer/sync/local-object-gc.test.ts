import { describe, expect, it, vi } from 'vitest';

import type { DbClient } from '../lib/db';
import type { SyncObjectGcResult } from '../platform';
import { reconcileNativeSyncObjects } from './local-object-gc';

function retainedRows(rows: Array<{ storageRef: string }>): DbClient {
  const from = vi.fn(async () => rows);
  return { select: vi.fn(() => ({ from })) } as unknown as DbClient;
}

describe('native SyncEngine local-object reconciliation', () => {
  it('passes the deduplicated durable SQLite inventory to the native confined GC', async () => {
    const db = retainedRows([
      { storageRef: 'syncobj:z-retained' },
      { storageRef: 'syncobj:a-retained' },
      { storageRef: 'syncobj:z-retained' },
    ]);
    const result: SyncObjectGcResult = {
      removedObjects: 2,
      removedTemporaryFiles: 1,
      skippedEntries: 0,
      skippedReason: null,
    };
    const gcOrphans = vi.fn(async () => result);
    const onSkipped = vi.fn();

    await expect(
      reconcileNativeSyncObjects({
        db,
        native: { gcOrphans },
        orphanAgeMs: 1234,
        onSkipped,
      }),
    ).resolves.toEqual(result);
    expect(gcOrphans).toHaveBeenCalledWith({
      retainedSourceRefs: ['syncobj:a-retained', 'syncobj:z-retained'],
      olderThanMs: 1234,
    });
    expect(onSkipped).not.toHaveBeenCalled();
  });

  it('reports entries the native sweep left in place once per sweep', async () => {
    const result: SyncObjectGcResult = {
      removedObjects: 1,
      removedTemporaryFiles: 2,
      skippedEntries: 3,
      skippedReason: 'unrecognized-name',
    };
    const onSkipped = vi.fn();

    await expect(
      reconcileNativeSyncObjects({
        db: retainedRows([]),
        native: { gcOrphans: vi.fn(async () => result) },
        onSkipped,
      }),
    ).resolves.toEqual(result);
    expect(onSkipped).toHaveBeenCalledTimes(1);
    expect(onSkipped).toHaveBeenCalledWith(result);
  });
});
