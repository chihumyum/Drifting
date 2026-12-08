import { and, eq } from 'drizzle-orm';
import type { DbTransaction } from '../lib/db';
import { BookElementTable, ElementPatchTable } from '../schema/drizzle';
import { createBookElementSqliteRepository } from '../sqlite-repo/element-repo';
import { createInlineMentionRepository } from '../sqlite-repo/inline-mention-repo';
import { createProjectAssetSqliteRepository } from '../sqlite-repo/project-asset-repo';
import { appendProjectAssetUnbindMutation, type SyncChangeBuilder } from '../sync/journal';
import { deleteEntityRelationsInTransaction } from './entity-relation-cleanup';
import {
  replaceElementAliasesInTransaction,
  replaceEntityKvEntriesInTransaction,
} from './normalized-kv-alias-authority';
import type { AtomicSyncWriter } from './sync-helpers';

export interface ElementDeletionReceipt {
  readonly deleted: boolean;
  readonly relationIds: string[];
  readonly patchIds: string[];
  readonly portraitAssetId: string | null;
}

/**
 * Delete one element for good inside the caller's authored transaction: its
 * curated relations, facts, aliases, patches, portrait metadata and derived
 * mention rows, then its row, together with their purges. SQLite drops the
 * patches with the element, as `element_patch.element_id` cascades, but their
 * lifecycles end only if the change-set purges them too. Until 2026-12-08 it
 * did not, and a device that later materialized the journal from scratch
 * failed that foreign key inserting them.
 */
export async function deleteElementForGoodInTransaction(
  tx: DbTransaction,
  sync: AtomicSyncWriter,
  changes: SyncChangeBuilder,
  input: { readonly projectId: string; readonly elementId: string },
): Promise<ElementDeletionReceipt> {
  const { projectId, elementId } = input;
  const [elementSnapshot] = await tx
    .select({ portraitAssetId: BookElementTable.portraitAssetId })
    .from(BookElementTable)
    .where(and(eq(BookElementTable.id, elementId), eq(BookElementTable.projectId, projectId)))
    .limit(1);
  const relationIds = await deleteEntityRelationsInTransaction(
    tx,
    sync,
    projectId,
    'element',
    elementId,
  );
  await replaceEntityKvEntriesInTransaction(tx, changes, {
    projectId,
    ownerKind: 'element',
    ownerId: elementId,
    namespace: 'facts',
    nextJson: '[]',
  });
  await replaceElementAliasesInTransaction(tx, changes, {
    projectId,
    elementId,
    aliases: [],
  });
  const patchIds = (
    await tx
      .select({ id: ElementPatchTable.id })
      .from(ElementPatchTable)
      .where(and(eq(ElementPatchTable.elementId, elementId), eq(ElementPatchTable.projectId, projectId)))
  ).map(({ id }) => id);
  const deleted = await createBookElementSqliteRepository(projectId, tx).delete(elementId);
  if (elementSnapshot?.portraitAssetId) {
    appendProjectAssetUnbindMutation(changes, elementSnapshot.portraitAssetId, {
      kind: 'element-portrait',
      id: elementId,
    });
    await createProjectAssetSqliteRepository(projectId, tx).delete(elementSnapshot.portraitAssetId);
  }
  const mentionRepository = createInlineMentionRepository(tx);
  await mentionRepository.deleteAllForTarget('element', elementId);
  await mentionRepository.deleteAllForSource('element', elementId);
  for (const patchId of patchIds) {
    await sync('elementPatch', 'delete', patchId, projectId);
  }
  await sync('element', 'delete', elementId, projectId);
  return {
    deleted,
    relationIds,
    patchIds,
    portraitAssetId: elementSnapshot?.portraitAssetId ?? null,
  };
}
