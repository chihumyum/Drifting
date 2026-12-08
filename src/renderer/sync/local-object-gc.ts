import type { DbClient } from '../lib/db';
import type { SyncObjectGcResult } from '../platform';
import { SyncLocalObjectTable } from '../schema/drizzle';
import { compareUtf8Bytewise } from './protocol';

export interface NativeSyncObjectGcPort {
  gcOrphans(input: {
    retainedSourceRefs: readonly string[];
    olderThanMs: number;
  }): Promise<SyncObjectGcResult>;
}

/**
 * Reconciles the native opaque-object directory against SQLite authority.
 *
 * The native side independently validates the managed root, canonical bucket
 * layout, entry names, symlinks and age threshold before deleting anything.
 * An entry it does not manage is left in place without stopping the sweep;
 * `onSkipped` hears about such entries once per sweep.
 */
export async function reconcileNativeSyncObjects(input: {
  db: DbClient;
  native: NativeSyncObjectGcPort;
  orphanAgeMs?: number;
  onSkipped?: (result: SyncObjectGcResult) => void;
}): Promise<SyncObjectGcResult> {
  const rows = await input.db
    .select({ storageRef: SyncLocalObjectTable.storageRef })
    .from(SyncLocalObjectTable);
  const retainedSourceRefs = [...new Set(rows.map((row) => row.storageRef))].sort(
    compareUtf8Bytewise,
  );
  const result = await input.native.gcOrphans({
    retainedSourceRefs,
    olderThanMs: input.orphanAgeMs ?? 24 * 60 * 60 * 1_000,
  });
  if (result.skippedEntries > 0) input.onSkipped?.(result);
  return result;
}
