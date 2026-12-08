import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const source = (path: string) => readFileSync(resolve(process.cwd(), path), 'utf8');

describe('unified Review surface acceptance', () => {
  it('uses one comment domain for comments, Copilot items, and TODOs', () => {
    const panel = source('src/renderer/components/rightBars/ReviewPanel.tsx');
    const card = source('src/renderer/features/comments/ReviewItemCard.tsx');
    const domain = source('src/renderer/domain/comment.ts');
    const useComment = source('src/renderer/usecase/useComment.ts');
    const toolRegistry = source('src/renderer/lib/agent/tool-registry.ts');

    expect(panel).toContain("type ReviewTypeFilter = 'all' | 'comment' | 'todo'");
    expect(source('src/renderer/store/ui-store.ts')).toContain("type ReviewScope = 'current' | 'project'");
    expect(panel).toContain("comment.kind === 'todo'");
    expect(panel).toContain("comment.kind !== 'todo'");
    expect(panel).toContain('commentBelongsToEntity');
    expect(card).toContain('convertToTodo(comment.id)');
    expect(card).toContain('revertToNote(comment.id)');
    expect(domain).toContain("export type CommentKind = 'note' | 'todo';");
    expect(domain).not.toContain("'exception'");
    expect(card).not.toContain('markException');
    expect(useComment).not.toContain('setCommentKind');
    expect(toolRegistry).not.toContain("Type.Literal('exception')");
    expect(
      existsSync(resolve(process.cwd(), 'src/renderer/components/rightBars/TodoPanel.tsx')),
    ).toBe(false);
  });

  it('mounts the shared Review panel in desktop and mobile right-sidebar presentations', () => {
    const desktop = source('src/renderer/shells/desktop/DesktopRightSidebar.tsx');
    const mobile = source('src/renderer/shells/mobile/desk/MobileDeskPanels.tsx');
    const store = source('src/renderer/store/ui-store.ts');

    expect(desktop).toContain("tab === 'review'");
    // A material tab scopes Review to its region comments (docs/material-workbench.md).
    expect(desktop).toContain('<ReviewPanel focused={focusedForReview} onOpenAgentTask=');
    // The phone's right desk: the same panels, Review scoped like the desktop's.
    expect(mobile).toContain('MOBILE_RIGHT_PANELS');
    expect(mobile).toContain("focused={materialId ? { kind: 'library_item', id: materialId } : focused}");
    expect(mobile).toContain("onOpenAgentTask={() => onPanelChange('companion')}");
    expect(store).toContain("activeRightPanel: 'review' | 'library' | 'stats'");
    expect(store).toContain("merged.activeRightPanel as string) === 'todo'");
  });

  it('opens the right desk from under the paper', () => {
    const css = source('src/styles/mobile-desk.css');
    const desk = source('src/renderer/shells/mobile/desk/MobileDesk.tsx');
    expect(css).toContain(".m-root[data-drawer='right'] { --m-paper-rest: calc(var(--m-sliver) - 100vw); }");
    expect(css).toContain('.m-under__side--right { right: 0; }');
    expect(desk).toContain('onToggleDrawer={(side) =>');
    expect(desk).toContain('<MobileRightSidebar');
  });

  it('keeps source navigation on the card header arrow', () => {
    const card = source('src/renderer/features/comments/ReviewItemCard.tsx');
    const css = source('src/styles/comments-review.css');
    const zh = source('src/renderer/locales/zh-CN.json');
    const en = source('src/renderer/locales/en.json');

    expect(card).toContain('{canJump && (');
    expect(card).toContain('className="review-card__text-link-button"');
    expect(card).toContain('onClick={jumpToAnchor}');
    expect(card).toContain('<BrushIcon name="arrow-back" size={10} />');
    expect(card).not.toContain('review-card__body--link');
    expect(css).toMatch(
      /\.review-card__text-link-button \{[\s\S]*?width: 14px;[\s\S]*?height: 14px;[\s\S]*?background: transparent;/,
    );
    expect(css).toContain('.review-card__text-link-button:focus-visible {');
    expect(zh).toContain('"jumpToText": "跳转到关联文字"');
    expect(en).toContain('"jumpToText": "Jump to linked text"');
  });

  it('reuses the flat workspace panel language on the compact radius ladder', () => {
    const panel = source('src/renderer/components/rightBars/ReviewPanel.tsx');
    const card = source('src/renderer/features/comments/ReviewItemCard.tsx');
    const css = source('src/styles/comments-review.css');
    const unifiedSurface = css.slice(css.indexOf('Unified Review panel'));

    expect(panel).toContain('className="review-panel__toolbar workspace-panel-header-row"');
    // One of several types slides a single glass slider; this-one-or-the-project
    // is a lock-like toggle whose word never changes.
    expect(panel).toContain('<GlassSlider\n          className="review-panel__type-filters"');
    // The header never wraps: when the three types don't fit beside the scope
    // toggle and the actions, they fold into one tab that opens on hover, with
    // hysteresis so fractional-DPI rounding cannot bounce between states.
    expect(panel).toContain('collapsed={collapseTypeFilters}\n          onNaturalWidth={setTypeFiltersWidth}');
    expect(panel).toContain('nextSliderCollapsed(collapsed, typeFiltersWidth, room)');
    expect(unifiedSurface).toMatch(/\.review-panel__toolbar \{[\s\S]*?flex-wrap: nowrap;/);
    expect(panel).toContain('<ScopeToggle\n          className="review-panel__scope-toggle"');
    expect(panel).not.toContain("t(`reviewPanel.scopes.${effectiveScope}`)");
    expect(panel).toContain('className="review-panel__list scroll-no-bar workspace-list"');
    expect(panel).not.toContain('<FilterChip');
    expect(panel).toContain('<GhostIconButton');
    expect(card).toContain('review-card--glass glass glass--rest glass--surface');
    expect(card).not.toContain("' workspace-list-row glass glass--surface'");
    // No right-click menu: the item's actions ride on its source hover card.
    expect(card).not.toContain('<ContextMenuSurface');
    expect(card).not.toContain('onContextMenu=');
    expect(card).toContain('actions={actions}');
    expect(card).toContain('sourceHover.open(articleRef.current)');
    expect(card).not.toContain('<footer className="review-card__actions">');
    // The sticky-note rail is retired (2026-11-04): no card offers to pin itself.
    expect(card).not.toMatch(/sticky/i);
    expect(panel).not.toMatch(/StickyNoteRail|sticky/i);

    expect(unifiedSurface).not.toMatch(/sticky-note|review-card--sticky/);
    expect(unifiedSurface).not.toContain('.review-panel__scope-toggle {');
    expect(unifiedSurface.match(/border-radius: var\(--radius-sm\);/g)?.length).toBeGreaterThanOrEqual(2);
    expect(unifiedSurface).not.toContain('border-radius: 5px;');
    expect(unifiedSurface).not.toContain('border-radius: 7px;');
    expect(unifiedSurface).not.toContain('background-image:');
    expect(unifiedSurface).not.toContain('box-shadow: 0 12px');
  });

  it('deletes a review item, its generic relations and its actions in one optimistic transaction', () => {
    const useComment = source('src/renderer/usecase/useComment.ts');
    const deleteStart = useComment.indexOf('const deleteComment = useCallback');
    const deleteEnd = useComment.indexOf('const convertToTodo = useCallback', deleteStart);
    const deletion = useComment.slice(deleteStart, deleteEnd);
    const forGood = source('src/renderer/usecase/comment-deletion.ts');

    expect(deletion).toContain("withoutRelationsForEntity(");
    expect(deletion).toContain("'comment',");
    expect(deletion).toContain('state.setEntityRelations(remainingRelations)');
    expect(deletion).toContain('setEntityRelations(relations)');
    expect(deletion).toContain('deleteCommentForGoodInTransaction(tx, sync, projectId, id)');
    expect(forGood.indexOf('deleteEntityRelationsInTransaction(tx')).toBeGreaterThan(-1);
    expect(forGood.indexOf('deleteEntityRelationsInTransaction(tx')).toBeLessThan(
      forGood.indexOf('createCommentRepository(projectId, tx).delete(commentId)'),
    );
    expect(forGood).toContain("sync('commentAction', 'delete', action.id, projectId)");
    expect(deletion).toContain("events.emit('comment:deleted', { commentId: id })");
  });

  it('respects deselected compose chips and allows unbinding direct targets on cards', () => {
    const panel = source('src/renderer/components/rightBars/ReviewPanel.tsx');
    const shelf = source('src/renderer/shells/desktop/views/DesktopSuperMemoMaterialView.tsx');
    const card = source('src/renderer/features/comments/ReviewItemCard.tsx');

    expect(panel).toContain('resolveComposedCommentTargets(');
    expect(shelf).toContain('resolveComposedCommentTargets(');
    expect(card).toContain('canUnbindCommentTarget(comment)');
    expect(card).toContain('commentUsecases.unbindCommentTarget(comment.id)');
    expect(card).toContain('commentUsecases.setCommentTarget(comment.id,');
  });
});
