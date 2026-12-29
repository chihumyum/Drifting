//! Undoing the author's structure from the window (author 2026-11-13).
//!
//! - ⌘Z / ⇧⌘Z (`edit::Undo`, `edit::Redo`) stay the prose editor's while
//!   one has the keyboard: its own undo of its own typing, unchanged. In a
//!   text field, a text area or the find bar they do nothing, as before; a
//!   dialog, Settings, search, the comment composer and the notification
//!   center keep them too. Anywhere else in an open book they undo or redo
//!   the author's latest undoable command in this book
//!   ([`dr_workspace::Workspace::undo_in`]), in the journal's order whatever
//!   it was (a 层级 turned off, a move, a rename, a field), and a notice says
//!   what it was and offers the other direction.
//! - What the author did with a button beside the text (a row of fields, a
//!   patch), in a dialog (the plot grid cleared) or with a comment (written,
//!   changed, resolved, wherever it is shown) leaves the keyboard in the
//!   text, or they go back there: until they write on, ⌘Z and ⇧⌘Z there are
//!   those steps' first ([`BesideText`]).
//! - An undo takes back what its step wrote and nothing else: where an Agent
//!   or another device wrote in the same place since, it stays theirs, and
//!   the notice says so ([`dr_workspace::Outcome::kept`]).
//! - The notice after turning a 层级 off, moving an entry or changing its
//!   template ([`super::toast`]) undoes exactly that step, and nothing if a
//!   newer step of the author's came after it in the book.
//! - A phone has no ⌘Z and no menu bar: the card behind ⋯ has 「撤销」, which
//!   says what it takes back ([`StructureUndo::next`]), and deleting an
//!   entry offers it in the notice too, as Project Home, where deleting the
//!   last open paper leads, has no ⋯ (author 2026-12-25).
//! - An Agent's commands are on its own journal stack (`agent:<session>`),
//!   never the author's: they are taken back through snapshot history.

use std::collections::VecDeque;

use dr_i18n::keys;
use dr_workspace::{Actor, EffectAction, journal::JournalEntry};
use gpui::{App, Context, Entity, Focusable as _, SharedString, Task, WeakEntity, Window};
use gpui_prose::ProseEditor;

use super::Workspace;
use super::toast::{Offer, offer_text};

/// The command that puts an entry back as a snapshot has it.
const RESTORE: &str = "entry_snapshot.restore";

/// Key contexts where ⌘Z is never the book's: typing in them is not a
/// journal step (dr-ui's inputs, the find bar), or a prose editor whose own
/// undo answers it.
const KEEP_CONTEXTS: &[&str] = &[
    dr_ui::input::field::KEY_CONTEXT,
    dr_ui::input::area::KEY_CONTEXT,
    super::find::KEY_CONTEXT,
    crate::keymap::EDITOR,
];

/// A committed new row of the workspace journal (`seq` in its key).
pub(super) fn is_journal_row(change: &dr_store::LocalChange) -> bool {
    change.table == dr_workspace::journal::TABLE && change.kind == dr_store::LocalChangeKind::Insert
}

/// One undo or redo the author asked for while another was still running.
#[derive(Clone, Debug)]
struct Request {
    redo: bool,
    only: Option<i64>,
    text: Option<SharedString>,
}

/// The steps the author took in the book beside `text` since they last wrote
/// there: what ⌘Z in it takes back before their words, newest first.
#[derive(Clone, Debug)]
struct BesideText {
    text: WeakEntity<ProseEditor>,
    /// [`ProseEditor::writes`] then: written in since, ⌘Z is the text's.
    writes: u64,
    /// The keyboard only went elsewhere: steps count from a comment on.
    comments: bool,
    done: usize,
    undone: usize,
    /// How many of the text's own steps were undone when a step here last
    /// came or went: ⇧⌘Z brings back first what was undone after it.
    words_undone: usize,
}

impl BesideText {
    /// Its text, unless the author has written there since.
    fn text(&self, cx: &App) -> Option<Entity<ProseEditor>> {
        let text = self.text.upgrade()?;
        (text.read(cx).writes() == self.writes).then_some(text)
    }
}

/// The window's undo and redo of book commands, one at a time.
#[derive(Default)]
pub struct StructureUndo {
    beside: Option<BesideText>,
    running: Option<Task<()>>,
    queued: VecDeque<Request>,
    /// On a phone, the step 「撤销」 takes back now, in the book it was read
    /// for ([`Workspace::read_next_undo`]).
    next: Option<(String, Option<JournalEntry>)>,
    reading: Option<Task<()>>,
}

impl Workspace {
    /// `edit::Undo` / `edit::Redo` reached the workspace: the book's when no
    /// editor, input or dialog keeps it ([`structure_has_keyboard`]),
    /// otherwise passed on (the editor's own `Undo` binding comes next).
    ///
    /// [`structure_has_keyboard`]: Workspace::structure_has_keyboard
    pub(super) fn on_edit_undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.structure_has_keyboard(window, cx) && !self.beside_text_first(redo, window, cx) {
            // The caret is in a prose editor: hand it the editor's own
            // undo. A key would fall through to the editor's binding once
            // this propagates, but the edit menu's item has no key to fall
            // through with, and an entry page is not wrapped in
            // `forward_edit_actions` (its fields are the book's to undo).
            let prose_undo = gpui_prose::input::actions::Undo;
            if window.is_action_available(&prose_undo, cx) {
                if redo {
                    window.dispatch_action(Box::new(gpui_prose::input::actions::Redo), cx);
                } else {
                    window.dispatch_action(Box::new(prose_undo), cx);
                }
                return;
            }
            let field: Box<dyn gpui::Action> = if redo {
                Box::new(dr_ui::input::field::Redo)
            } else {
                Box::new(dr_ui::input::field::Undo)
            };
            if window.is_action_available(&*field, cx) {
                window.dispatch_action(field, cx);
                return;
            }
            cx.propagate();
            return;
        }
        // Taken here, the key no longer reaches the entry page's own key
        // listener, which lets go of a section held in view when the author
        // presses a key in the page (`EntryPage::pinned`): let go for it, as
        // before, when the keyboard is in that page.
        let pages: Vec<_> = self.editors.values().filter_map(|p| p.v3.clone()).collect();
        for page in pages {
            if page.read(cx).focus.contains_focused(window, cx) {
                page.update(cx, |page, cx| page.release_pin(cx));
            }
        }
        self.undo_in_book(redo, None, None, cx);
    }

    /// Whether ⌘Z here is the book's: a book is open and in front, nothing
    /// covers it that keeps the keys, and the keyboard is in no prose editor
    /// (the editor's own undo, `gpui_prose`'s `Undo`, is not available along
    /// the focus path) and no text input.
    pub fn structure_has_keyboard(&self, window: &Window, cx: &App) -> bool {
        if self.book_id.is_empty()
            || self.library.is_none()
            || self.book.v3().is_none()
            || self.shelf_open
            || self.modal()
            || self.settings.is_some()
            || self.search.is_some()
            || self.composer.is_some()
            || self.notifications_open
            || self.account_open
        {
            return false;
        }
        if window.is_action_available(&gpui_prose::input::actions::Undo, cx) {
            return false;
        }
        !window
            .context_stack()
            .iter()
            .any(|c| KEEP_CONTEXTS.iter().any(|name| c.contains(name)))
    }

    /// The author pressed beside `text`, which keeps the keyboard
    /// ([`Workspace::pressing_paper`]).
    pub(super) fn pressed_beside(&mut self, text: &Entity<ProseEditor>, cx: &App) {
        self.count_beside(text, false, cx);
    }

    fn count_beside(&mut self, text: &Entity<ProseEditor>, comments: bool, cx: &App) {
        let beside = &mut self.structure_undo.beside;
        if let Some(beside) = beside
            && beside.text(cx).as_ref() == Some(text)
        {
            beside.comments &= comments;
            return;
        }
        let read = text.read(cx);
        *beside = Some(BesideText {
            text: text.downgrade(),
            writes: read.writes(),
            comments,
            done: 0,
            undone: 0,
            words_undone: read.undone_steps(),
        });
    }

    /// The text the author was in, or the page's own: the one that has the
    /// keyboard next ([`Workspace::refocus`]).
    fn text_left(&self, cx: &App) -> Option<Entity<ProseEditor>> {
        if self.is_phone() {
            return None;
        }
        let text = self.gave_focus.as_ref().and_then(|had| {
            let mut texts = self.all_prose(cx).into_iter();
            texts.find(|prose| prose.focus_handle(cx) == *had)
        });
        text.or_else(|| self.focused_prose(cx))
    }

    /// A dialog opens: what the author does in the book with it is done
    /// beside the text that has the keyboard after it.
    pub(crate) fn asked_beside(&mut self, cx: &App) {
        if let Some(text) = self.text_left(cx) {
            self.pressed_beside(&text, cx);
        }
    }

    /// The keyboard is not in a text, or the author pressed in the right
    /// column: what they do to a comment now is done beside the text they
    /// go back to.
    pub(super) fn comments_beside(&mut self, cx: &App) {
        if let Some(text) = self.text_left(cx) {
            self.count_beside(&text, true, cx);
        }
    }

    /// Whether ⌘Z (`redo`: ⇧⌘Z) in the text with the keyboard is first for
    /// a step taken beside it.
    fn beside_text_first(&self, redo: bool, window: &Window, cx: &App) -> bool {
        let Some(beside) = &self.structure_undo.beside else {
            return false;
        };
        let Some(text) = beside.text(cx) else {
            return false;
        };
        text.focus_handle(cx).is_focused(window)
            && if redo {
                beside.undone > 0 && text.read(cx).undone_steps() <= beside.words_undone
            } else {
                beside.done > 0
            }
    }

    /// Undoes (or with `redo`, redoes) the author's latest command in the
    /// open book, or only journal row `only` when that is still the one.
    /// Then a notice says what (`text`, or the row described) and offers the
    /// other direction. One at a time: a request while one runs waits.
    pub(super) fn undo_in_book(
        &mut self,
        redo: bool,
        only: Option<i64>,
        text: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let Some(beside) = &mut self.structure_undo.beside
            && let Some(prose) = beside.text(cx)
        {
            let (from, to) = if redo {
                (&mut beside.undone, &mut beside.done)
            } else {
                (&mut beside.done, &mut beside.undone)
            };
            if *from > 0 {
                *from -= 1;
                *to += 1;
                beside.words_undone = prose.read(cx).undone_steps();
            }
        }
        let request = Request { redo, only, text };
        if self.structure_undo.running.is_some() {
            self.structure_undo.queued.push_back(request);
            return;
        }
        self.run_undo(request, cx);
    }

    fn run_undo(&mut self, request: Request, cx: &mut Context<Self>) {
        let (Some(lib), false) = (self.library.clone(), self.book_id.is_empty()) else {
            self.structure_undo.queued.clear();
            return;
        };
        let book = self.book_id.clone();
        let Request { redo, only, text } = request;
        let job = cx.background_executor().spawn({
            let book = book.clone();
            async move {
                if redo {
                    lib.redo_in(&Actor::User, &book, only)
                } else {
                    lib.undo_in(&Actor::User, &book, only)
                }
            }
        });
        self.structure_undo.running = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |ws, cx| {
                ws.structure_undo.running = None;
                ws.read_next_undo(cx);
                match result {
                    Ok(Some(done)) if ws.book_id == book => {
                        let dead = done.entry.state == "dead";
                        // A restored snapshot is taken back whole or not at
                        // all: written in since, it stays, and why is said.
                        if dead && done.outcome.kept && done.entry.command == RESTORE {
                            let why = if redo {
                                keys::entry_snapshot::REDO_CHANGED
                            } else {
                                keys::entry_snapshot::UNDO_CHANGED
                            };
                            ws.toast_error(crate::t(cx, why), cx);
                        } else {
                            let text = text.unwrap_or_else(|| describe(&done.entry, &ws.book, cx));
                            // Others wrote over it since: said, with nothing
                            // to take back when none of the step went back.
                            let text = if done.outcome.kept {
                                offer_text(text, &crate::t(cx, keys::shell_ui::UNDO_KEPT))
                            } else {
                                text
                            };
                            let offer = (!dead).then(|| Offer {
                                book: book.clone(),
                                seq: done.entry.seq,
                                redo: !redo,
                            });
                            ws.notice(text, offer, cx);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        log::warn!("undo in the book failed: {error}");
                        let text = crate::t(cx, keys::common::SAVE_FAILED);
                        ws.toast_error(text, cx);
                    }
                }
                if let Some(next) = ws.structure_undo.queued.pop_front() {
                    ws.run_undo(next, cx);
                }
            })
            .ok();
        }));
    }

    /// On a phone, reads which step 「撤销」 takes back in the open book.
    pub(super) fn read_next_undo(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), true) = (self.library.clone(), self.phone.on) else {
            return;
        };
        let book = self.book_id.clone();
        if book.is_empty() {
            return;
        }
        let job = cx.background_executor().spawn({
            let book = book.clone();
            async move { lib.next_undo_in(&Actor::User, &book) }
        });
        self.structure_undo.reading = Some(cx.spawn(async move |this, cx| {
            let read = job.await;
            this.update(cx, |ws, cx| {
                match read {
                    Ok(next) => ws.structure_undo.next = Some((book, next)),
                    Err(error) => log::warn!("the last step could not be read: {error}"),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// On a phone, the step 「撤销」 takes back in the open book. The first
    /// call in a book asks for it.
    pub(super) fn next_undo(&mut self, cx: &mut Context<Self>) -> Option<JournalEntry> {
        let read = self
            .structure_undo
            .next
            .as_ref()
            .is_some_and(|(book, _)| *book == self.book_id);
        if !read {
            if self.structure_undo.reading.is_none() {
                self.read_next_undo(cx);
            }
            return None;
        }
        self.structure_undo.next.as_ref()?.1.clone()
    }

    /// New journal rows (`ws_journal` inserts, their `seq`): a step of the
    /// author's makes an older offer stale, and a move or a deletion of an
    /// entry in the open book offers its own 「撤销」 — wherever it was made
    /// from (the sidebar, a list, a board, the element overview, the card of
    /// a name in the text, where ⌘Z is the text's).
    pub(super) fn journal_recorded(&mut self, seqs: Vec<i64>, cx: &mut Context<Self>) {
        let (Some(lib), Some(&newest)) = (self.library.clone(), seqs.iter().max()) else {
            return;
        };
        self.read_next_undo(cx);
        let job = cx
            .background_executor()
            .spawn(async move { lib.journal(Some("user"), 8) });
        cx.spawn(async move |this, cx| {
            let Ok(rows) = job.await else {
                return;
            };
            this.update(cx, |ws, cx| {
                // Newest first; only the author's rows are read.
                let Some(at) = rows.iter().position(|r| r.seq == newest) else {
                    return;
                };
                let row = &rows[at];
                ws.drop_stale_offer(row.seq, row.book.as_deref(), cx);
                let steps = rows.iter().rev().filter(|row| {
                    seqs.contains(&row.seq)
                        && row.undoable
                        && row.state == "live"
                        && row.book.as_deref() == Some(ws.book_id.as_str())
                });
                if let Some(beside) = &mut ws.structure_undo.beside
                    && let Some(prose) = beside.text(cx)
                {
                    for step in steps {
                        beside.undone = 0;
                        beside.words_undone = prose.read(cx).undone_steps();
                        let counts = !beside.comments
                            || beside.done > 0
                            || step.command.starts_with("comment.");
                        beside.done += usize::from(counts);
                    }
                }
                let in_book = row.book.as_deref() == Some(ws.book_id.as_str());
                let made_with = rows.get(at + 1);
                let offered = is_offered_move(row, made_with) || is_deletion(row);
                if in_book && offered {
                    let text = describe(row, &ws.book, cx);
                    let book = ws.book_id.clone();
                    ws.offer_undo(text, &book, row.seq, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// A move the notice offers to undo: an author's undoable `entry.move`,
/// not the second half of making an entry (`新建下一章` creates the entry,
/// then moves it into place: undoing only the move would be no undo of
/// what the author did).
fn is_offered_move(row: &JournalEntry, before: Option<&JournalEntry>) -> bool {
    if row.command != "entry.move" || !row.undoable || row.state != "live" {
        return false;
    }
    let moved: Vec<&str> = row
        .effects
        .iter()
        .filter(|e| e.kind == "entry" && e.action == EffectAction::Moved)
        .map(|e| e.id.as_str())
        .collect();
    let just_made = before.is_some_and(|b| {
        b.command == "entry.create"
            && b.book == row.book
            && b.effects.iter().any(|e| {
                e.kind == "entry"
                    && e.action == EffectAction::Created
                    && moved.contains(&e.id.as_str())
            })
    });
    !moved.is_empty() && !just_made
}

/// An entry put into Recently Deleted, with what lived under it.
fn is_deletion(row: &JournalEntry) -> bool {
    row.command == "entry.trash" && row.undoable && row.state == "live"
}

/// What a journal row did, for a notice: [`step`], or 「撤销」 alone for a step
/// nothing says more about.
pub fn describe(row: &JournalEntry, book: &crate::book::Book, cx: &App) -> SharedString {
    step(row, book, cx).unwrap_or_else(|| crate::t(cx, keys::shell_ui::MENU_UNDO))
}

/// What a journal row did: the existing label of what it is about (「层级」,
/// 「移动」, 「批注」) and the name of what it touched, `label · name`, or the
/// one of them there is. An entry the row does not name (`entry.move` names
/// none) is named by its title in `book`, also after it was deleted.
pub(super) fn step(row: &JournalEntry, book: &crate::book::Book, cx: &App) -> Option<SharedString> {
    let v3 = book.v3();
    let first = row.effects.first();
    let label = match row.command.as_str() {
        "entry.set_level" => Some(keys::v3_shell::LEVEL_SWITCH),
        "entry.set_auto_link" | "entry.set_below_auto_link" => Some(keys::v3_levels::AUTO_LINK),
        "entry.trash" => Some(keys::v3_shell::TRASH),
        _ => first.and_then(|e| match (e.kind.as_str(), e.action) {
            ("entry", EffectAction::Moved) => Some(keys::plot_grid::MOVE),
            ("comment", _) => Some(keys::v3_review::COMMENT_BUTTON),
            ("membership", _) => Some(keys::v3_shell::BELONG_TO),
            ("time_pin", _) => Some(keys::project_templates::TIME_PINS),
            ("relation" | "relation_type" | "relation_row", _) => {
                Some(keys::relation_graph::RELATIONS)
            }
            ("memory", _) => Some(keys::project_memory::TITLE),
            ("plot_grid", _) => Some(keys::template_editor::PLOT_GRID),
            ("patch", _) => Some(keys::template_editor::PATCHES),
            _ => None,
        }),
    }
    .map(|key| crate::t(cx, key));
    let title = |id: &str| {
        let live = v3?.entry(id).map(|entry| entry.title.clone());
        live.or_else(|| v3?.trashed_titles.get(id).cloned())
    };
    let name = row.effects.iter().find_map(|e| {
        let name = match &e.name {
            Some(name) => name.clone(),
            None if e.kind == "entry" => title(&e.id)?,
            // `<entry>/<module>`.
            None if e.kind == "plot_grid" => title(e.id.split('/').next()?)?,
            None if e.kind == "timeline_view" => v3?.timeline_view(&e.id)?.name.clone(),
            None => return None,
        };
        let name = name.trim().to_owned();
        (!name.is_empty()).then_some(name)
    });
    match (label, name) {
        (Some(label), name) => Some(offer_text(label, name.as_deref().unwrap_or_default())),
        (None, Some(name)) => Some(name.into()),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_workspace::Effect;

    fn row(seq: i64, command: &str, effects: Vec<Effect>) -> JournalEntry {
        JournalEntry {
            seq,
            ts: 0,
            actor: "user".into(),
            command: command.into(),
            book: Some("b".into()),
            effects,
            state: "live".into(),
            undoable: true,
        }
    }

    fn effect(action: EffectAction, id: &str) -> Effect {
        Effect {
            action,
            kind: "entry".into(),
            id: id.into(),
            name: None,
        }
    }

    #[test]
    fn a_move_is_offered_unless_it_places_the_entry_just_made() {
        let moved = row(2, "entry.move", vec![effect(EffectAction::Moved, "e")]);
        assert!(is_offered_move(&moved, None));
        let other = row(1, "entry.update", vec![effect(EffectAction::Updated, "e")]);
        assert!(is_offered_move(&moved, Some(&other)));
        // 「新建下一章」: created, then moved into place.
        let made = row(1, "entry.create", vec![effect(EffectAction::Created, "e")]);
        assert!(!is_offered_move(&moved, Some(&made)));
        let made_other = row(1, "entry.create", vec![effect(EffectAction::Created, "f")]);
        assert!(is_offered_move(&moved, Some(&made_other)));
        // Not a move, or nothing to undo.
        assert!(!is_offered_move(&other, None));
        let mut undone = moved.clone();
        undone.state = "undone".into();
        assert!(!is_offered_move(&undone, None));
        let mut fixed = moved.clone();
        fixed.undoable = false;
        assert!(!is_offered_move(&fixed, None));
    }
}
