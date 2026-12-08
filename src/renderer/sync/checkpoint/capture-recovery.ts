import type { SyncEngineCheckpointHook } from '../engine';
import { SyncSnapshotCaptureError } from '../engine/cycle';
import { NormalizedOrderAuthorityMissingError } from './domain-catalog';

/** What one failed checkpoint capture met, and what was done about it. */
export interface CheckpointCaptureFailure {
  readonly error: SyncSnapshotCaptureError;
  /**
   * The order-authority repair this failure started: how many entities it
   * placed, or what stopped it. Null when the failure was something else.
   */
  readonly repair: { readonly placed: number } | { readonly failed: unknown } | null;
}

export interface CheckpointCaptureRecovery {
  /**
   * Gives every ordered entity that lacks one an order register through the
   * authored write path, so the repair syncs; returns how many it placed.
   */
  readonly repairOrderAuthority: () => Promise<number>;
  /** Once per failed capture, after any repair ran. */
  readonly report: (failure: CheckpointCaptureFailure) => void;
}

/**
 * A checkpoint capture that fails does not fail its cycle (the lane keeps it
 * in status), so this is where it is reported and, when the state allows,
 * repaired. A missing order register is repaired before the error goes on:
 * the repair commits as an ordinary local change-set, the next cycle seals
 * and uploads it, and that cycle's checkpoint can be captured.
 */
export function withCheckpointCaptureRecovery(
  hook: SyncEngineCheckpointHook,
  recovery: CheckpointCaptureRecovery,
): SyncEngineCheckpointHook {
  return {
    async captureIfDue(input) {
      try {
        return await hook.captureIfDue(input);
      } catch (error) {
        if (!(error instanceof SyncSnapshotCaptureError) || input.signal.aborted) throw error;
        let repair: CheckpointCaptureFailure['repair'] = null;
        if (error.cause instanceof NormalizedOrderAuthorityMissingError) {
          try {
            repair = { placed: await recovery.repairOrderAuthority() };
          } catch (repairError) {
            repair = { failed: repairError };
          }
        }
        recovery.report({ error, repair });
        throw error;
      }
    },
  };
}
