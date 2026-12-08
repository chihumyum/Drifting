import type { DbTransaction } from '../lib/db';
import {
  createCommentActionRepository,
  createCommentRepository,
} from '../sqlite-repo/comment-repo';
import { deleteEntityRelationsInTransaction } from './entity-relation-cleanup';
import type { AtomicSyncWriter } from './sync-helpers';

export interface CommentDeletionReceipt {
  readonly relationIds: string[];
  readonly actionIds: string[];
}

/**
 * Delete one comment for good inside the caller's authored transaction: its
 * curated relations, its row, and the purge of the comment and of every
 * action recorded on it (an Agent task started from a TODO is one). SQLite
 * drops the actions with the comment, as `comment_action.comment_id`
 * cascades, but their lifecycles end only if the change-set purges them too.
 * Until 2026-12-08 it did not, and a device that later materialized the
 * journal from scratch failed that foreign key inserting them.
 */
export async function deleteCommentForGoodInTransaction(
  tx: DbTransaction,
  sync: AtomicSyncWriter,
  projectId: string,
  commentId: string,
): Promise<CommentDeletionReceipt> {
  const relationIds = await deleteEntityRelationsInTransaction(tx, sync, projectId, 'comment', commentId);
  const actions = await createCommentActionRepository(projectId, tx).findByComment(commentId);
  await createCommentRepository(projectId, tx).delete(commentId);
  await sync('comment', 'delete', commentId, projectId);
  for (const action of actions) {
    await sync('commentAction', 'delete', action.id, projectId);
  }
  return { relationIds, actionIds: actions.map((action) => action.id) };
}
