import { and, eq, ne } from 'drizzle-orm';

import type { DbClient, DbTransaction } from '../lib/db';
import { LibraryItemTable, SyncEntityLifecycleTable } from '../schema/drizzle';
import {
  appendAuthoredOrderMove,
  authoredOrderRebalanceEntries,
  compareAuthoredOrderEntries,
  findActiveSyncGenerationInTransaction,
  readAuthoredOrderEntriesInTransaction,
  runAuthoredTransaction,
  type AuthoredOrderRebalanceEntry,
} from '../sync/journal';
import { compareUtf8Bytewise } from '../sync/protocol';

/**
 * Order registers for library items that have none (docs/sync-engine/
 * phase1-normalized-authority.md). Every create path of this client writes
 * one, but a material whose writer left it out (`drifting-core`'s library
 * writer journals none) has no place a checkpoint can rebuild, so no
 * checkpoint could be captured.
 *
 * Each missing item is placed after the last item that has one, in UTF-8 id
 * order, as one ordinary local change-set. Several devices may repair at
 * once, and the result converges:
 * - an order register is a per-item last-writer-wins register under the
 *   total sync order, so whichever repair wins, every replica keeps the same
 *   one, in any arrival order;
 * - which items are missing, and the keys they get, are a function of
 *   replicated state alone (rows, lifecycles, registers), so devices that
 *   have seen the same history write the same keys and the winner does not
 *   matter; devices that have not still converge on one winner, and an equal
 *   key for two items is ordered by id like any tie;
 * - an item that has a register is never written again, so once one repair
 *   arrives no device repairs that item a second time.
 */
export async function planLibraryItemOrderRepairInTransaction(
  tx: DbTransaction,
  projectId: string,
): Promise<readonly AuthoredOrderRebalanceEntry[]> {
  const generation = await findActiveSyncGenerationInTransaction(tx, projectId);
  if (!generation) return [];
  const placed = await placedLibraryItems(tx, projectId);
  const [items, lifecycles] = await Promise.all([
    tx
      .select({ id: LibraryItemTable.id })
      .from(LibraryItemTable)
      .where(eq(LibraryItemTable.projectId, projectId)),
    tx
      .select({ entityId: SyncEntityLifecycleTable.entityId, state: SyncEntityLifecycleTable.state })
      .from(SyncEntityLifecycleTable)
      .where(
        and(
          eq(SyncEntityLifecycleTable.syncGenerationId, generation.syncGenerationId),
          eq(SyncEntityLifecycleTable.entityKind, 'library-item'),
        ),
      ),
  ]);
  const placedIds = new Set(placed.map((entry) => entry.entityId));
  const stateById = new Map(lifecycles.map((row) => [row.entityId, row.state] as const));
  const missing = items
    .map((item) => item.id)
    // A trashed or purged item cannot be written; its row is a different fault.
    .filter((id) => !placedIds.has(id) && (stateById.get(id) ?? 'live') === 'live')
    .sort(compareUtf8Bytewise);
  if (missing.length === 0) return [];
  return authoredOrderRebalanceEntries(missing, {
    left: placed.length > 0 ? placed[placed.length - 1]!.positionKey : null,
  });
}

/**
 * Live registers at the current incarnation in the project's scope: what a
 * checkpoint accepts, and the bound a new key goes after.
 */
function placedLibraryItems(tx: DbTransaction, projectId: string) {
  return readAuthoredOrderEntriesInTransaction(tx, {
    projectId,
    listKind: 'library-item',
    scope: projectId,
  });
}

/**
 * The numeric `orderKey` is this device's projection of the registers; other
 * devices rank the whole list when the repair arrives, so this one does too.
 */
async function projectLibraryItemOrderInTransaction(
  tx: DbTransaction,
  projectId: string,
  repaired: readonly AuthoredOrderRebalanceEntry[],
): Promise<void> {
  const ranked = [...(await placedLibraryItems(tx, projectId)), ...repaired].sort(
    compareAuthoredOrderEntries,
  );
  for (const [rank, entry] of ranked.entries()) {
    await tx
      .update(LibraryItemTable)
      .set({ orderKey: rank })
      .where(
        and(
          eq(LibraryItemTable.id, entry.entityId),
          eq(LibraryItemTable.projectId, projectId),
          ne(LibraryItemTable.orderKey, rank),
        ),
      );
  }
}

class NothingToRepair extends Error {}

/**
 * Repairs one project's library order authority; returns how many items it
 * placed. Writes nothing (and journals nothing) when none is missing.
 */
export async function repairLibraryItemOrderAuthority(input: {
  readonly db: DbClient;
  readonly projectId: string;
  readonly run?: typeof runAuthoredTransaction;
}): Promise<number> {
  const planned = await input.db.transaction((tx) =>
    planLibraryItemOrderRepairInTransaction(tx, input.projectId),
  );
  if (planned.length === 0) return 0;
  const run = input.run ?? runAuthoredTransaction;
  try {
    return await run(input.projectId, 'library.order-repair', async ({ tx, changes }) => {
      // Re-planned inside the write: a remote apply may have placed some.
      const entries = await planLibraryItemOrderRepairInTransaction(tx, input.projectId);
      if (entries.length === 0) throw new NothingToRepair();
      for (const entry of entries) {
        appendAuthoredOrderMove(changes, {
          listKind: 'library-item',
          scope: input.projectId,
          entityId: entry.entityId,
          positionKey: entry.positionKey,
        });
      }
      await projectLibraryItemOrderInTransaction(tx, input.projectId, entries);
      return entries.length;
    });
  } catch (error) {
    if (error instanceof NothingToRepair) return 0;
    throw error;
  }
}
