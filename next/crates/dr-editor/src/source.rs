//! The text source on Drifting's storage: gpui-prose's `ProseSource` over a
//! workspace editing session.
//!
//! - **Writes and undo** go through F3's [`ProseSession`]: every edit is a
//!   `dr-doc` transaction in the document holder's write job (origin `user`,
//!   one commit, persisted before its event, seen by the workspace's caches
//!   and derived indexes); undo and redo are the session's `ProseUndo`, which
//!   never undoes an Agent's or a sync's commit.
//! - **Reads** run on the holder thread through dr-store's [`DocHandle`] (the
//!   same holder the session writes to), between queued writes, so they never
//!   see half a commit. The body is read raw (`to_delta`) with gpui-prose's
//!   reading rules, which are the schema's.
//! - **Events** come from a subscription on the body text: every commit on
//!   the holder (the author's, an Agent's command, a sync import, a repair)
//!   lands in a queue, with the inserted text's marks, so typing never makes
//!   the editor re-read a paragraph.
//! - **Anchors** are made and resolved on the holder thread (resolving can
//!   commit implicitly, which must not split a queued write).
//!
//! Other threads write this document, so the source keeps a count of the
//! events pushed (on the holder thread) and taken (by the editor). A read
//! that sees more commits than the editor has taken flags a resync; the
//! editor then rebuilds its mirror from [`ProseSource::resync`], which reads
//! and drops the queue in one holder job.

use std::any::Any;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use dr_doc::schema::prose::BODY;
use dr_store::{DocHandle, OpenDoc};
use dr_workspace::{ProseSession, Workspace, WsError};
use gpui_prose::text::{
    Anchor, Edit, EditResult, ORIGIN_USER, ProseSource, Resolved, SourceEvent, SourceParagraph,
    change_of, ops_of, read_paragraphs,
};
use loro::cursor::PosType;
use loro::{ContainerTrait, EventTriggerKind, LoroDoc, Subscription};

use crate::convert::{self, OwnedEdit};

#[derive(Default)]
struct Queue {
    events: Vec<SourceEvent>,
    /// Events pushed since the source opened.
    pushed: u64,
    /// Of those, the author's (`user`): each is one item on the undo stack.
    pushed_user: u64,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    /// A read saw commits the editor had not taken.
    stale: AtomicBool,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The count of a document's events the holder has pushed. Read inside a
/// holder job, it says which state of the document that job saw; compare
/// it with [`SessionSource::taken`] to know whether the editor shows the
/// same state (positions found off the main thread are only right then).
#[derive(Clone)]
pub(crate) struct EventCount(Arc<Shared>);

impl EventCount {
    pub(crate) fn now(&self) -> u64 {
        self.0.queue().pushed
    }
}

/// gpui-prose's text source on one of the workspace's prose documents.
pub struct SessionSource {
    doc_id: String,
    /// Shared with the document's embeds (a table's cells write through it,
    /// so their commits land on the same undo stack).
    session: Arc<ProseSession>,
    handle: DocHandle,
    shared: Arc<Shared>,
    /// Events handed to the editor.
    taken: u64,
    /// Write other origins straight through the holder (tests).
    foreign_writes: bool,
    pub(crate) guard_rich: bool,
    /// The last edit, undo or redo was refused.
    refused: bool,
    _subscription: Subscription,
}

impl SessionSource {
    /// Stage a rich host edit against exactly the source events the displayed
    /// documents took. All holders are reserved before any guard is checked;
    /// every conversion/guard/storage error rejects the complete group.
    pub(crate) fn edit_group(
        docs: &[&gpui_prose::ProseDoc],
        edits: Vec<Vec<OwnedEdit>>,
    ) -> Result<Vec<EditResult>, WsError> {
        if docs.len() != edits.len() {
            return Err(WsError::Invalid("edit group shape".into()));
        }
        let sources = docs
            .iter()
            .map(|doc| {
                doc.source_as::<Self>()
                    .ok_or_else(|| WsError::Invalid("unsupported cross-document source".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if edits
            .iter()
            .flatten()
            .any(|e| matches!(e, OwnedEdit::Embed { .. }))
        {
            let ([source], Some(edits)) = (&sources[..], edits.into_iter().next()) else {
                return Err(WsError::Invalid("embeds across documents".into()));
            };
            return Ok(vec![source.write_embeds(edits)?]);
        }
        let sessions = sources
            .iter()
            .map(|s| s.session.as_ref())
            .collect::<Vec<_>>();
        ProseSession::edit_atomic(&sessions, |copies| {
            // Validate ALL observations before even mutating a detached copy.
            for s in &sources {
                if s.shared.queue().pushed != s.taken {
                    return Err(WsError::Conflict("stale cross-document selection".into()));
                }
            }
            sources
                .iter()
                .zip(edits)
                .map(|(s, edits)| {
                    let doc = &copies[&s.doc_id];
                    let before = doc.state_frontiers();
                    let id = dr_model::DocId::parse(&s.doc_id)
                        .map_err(|e| WsError::Invalid(e.to_string()))?;
                    let body = dr_doc::prose::BorrowedProse::new(doc, &id)?;
                    let mut txn = body.txn();
                    let mut result = EditResult::default();
                    for edit in edits {
                        result.merge(convert::apply_v3(&mut txn, edit)?);
                    }
                    result.undo_items = usize::from(doc.state_frontiers() != before);
                    Ok(result)
                })
                .collect()
        })
    }

    /// [`Self::edit_group`] on one document, with embeds: an embed has an
    /// entry beside the text, which the transaction across documents, made of
    /// text alone, does not write.
    fn write_embeds(&self, edits: Vec<OwnedEdit>) -> Result<EditResult, WsError> {
        let (shared, taken) = (self.shared.clone(), self.taken);
        let mut result = self.session.edit_shown(move |txn| {
            if shared.queue().pushed != taken {
                return Err(dr_doc::DocError::NotInProfile("stale editor observation"));
            }
            let mut merged = EditResult::default();
            for edit in edits {
                merged.merge(convert::apply_v3(txn, edit)?);
            }
            Ok(merged)
        })?;
        result.undo_items = 1;
        Ok(result)
    }

    /// Opens prose document `doc_id` (`node:<id>`, `idea:<id>`, …) for the
    /// author: an editing session on the workspace and a read handle on the
    /// same holder.
    pub fn open(ws: &Workspace, doc_id: &str) -> Result<SessionSource, WsError> {
        Self::open_inner(ws, doc_id, false)
    }

    /// Like [`Self::open`], when the caller has already verified `doc_id`
    /// belongs to a canonical v3 book (avoids repeating `doc_info` + `is_book`
    /// across every chapter of a whole-book open).
    pub(crate) fn open_verified_v3(ws: &Workspace, doc_id: &str) -> Result<SessionSource, WsError> {
        Self::open_inner(ws, doc_id, true)
    }

    fn open_inner(
        ws: &Workspace,
        doc_id: &str,
        verified_v3: bool,
    ) -> Result<SessionSource, WsError> {
        let editable = match dr_model::DocId::parse(doc_id) {
            Ok(dr_model::DocId::Body(_) | dr_model::DocId::Material(_)) => true,
            Ok(dr_model::DocId::Template(t)) => t.entry_module().is_some(),
            _ => false,
        };
        if !editable {
            return Err(WsError::Invalid(
                "only canonical body, template prose, and material documents can be edited".into(),
            ));
        }
        if !verified_v3
            && let Some(book) = ws.library().doc_info(doc_id)?.and_then(|d| d.book_id)
            && !crate::v3::is_book(ws, &book)?
        {
            return Err(WsError::Invalid(
                "only canonical v3 books can be edited".into(),
            ));
        }
        let session = ws.prose_session(doc_id)?;
        // The session opened the holder; this handle shares it.
        let handle = ws
            .library()
            .open_doc(doc_id, OpenDoc::Existing)
            .map_err(WsError::from)?;
        let shared = Arc::<Shared>::default();
        let subscription = {
            let shared = shared.clone();
            handle
                .read(move |doc| subscribe(doc, shared))
                .map_err(WsError::from)?
        };
        Ok(SessionSource {
            doc_id: doc_id.to_owned(),
            session: Arc::new(session),
            handle,
            shared,
            taken: 0,
            foreign_writes: false,
            guard_rich: false,
            refused: false,
            _subscription: subscription,
        })
    }

    /// Lets edits with an origin other than the author's through, written
    /// straight to the holder with that origin. For tests and tools that
    /// stand in for another writer (gpui-prose's conformance suite writes an
    /// Agent's text between the author's); the app never turns it on, since
    /// Agents write through the workspace's commands.
    pub fn with_foreign_writes(mut self) -> SessionSource {
        self.foreign_writes = true;
        self
    }

    fn write_foreign(&mut self, edit: OwnedEdit, origin: &str) -> EditResult {
        let Some(store_origin) = dr_store::Origin::parse(origin) else {
            log::warn!("dr-editor: unknown origin {origin:?}; not written");
            return EditResult::default();
        };
        let doc_id = match dr_model::DocId::parse(&self.doc_id) {
            Ok(d) => d,
            Err(e) => {
                log::error!("dr-editor: {e}");
                return EditResult::default();
            }
        };
        let written = self.handle.write(store_origin, move |doc| {
            let prose = dr_doc::prose::BorrowedProse::new(doc, &doc_id)?;
            let mut txn = prose.txn();
            convert::apply_v3(&mut txn, edit)
        });
        match written {
            Ok((Ok(result), _)) => result,
            Ok((Err(e), _)) => {
                log::error!("dr-editor: foreign edit failed: {e}");
                EditResult::default()
            }
            Err(e) => {
                log::error!("dr-editor: foreign edit failed: {e}");
                EditResult::default()
            }
        }
    }

    /// The author's edits as one commit. Commits of other writers the editor
    /// has not taken yet stand between what it shows and the document: the
    /// edits are moved over them first, so a character goes in after the one
    /// the author typed before it, not that many characters off. An edit
    /// that is refused is not written ([`ProseSource::take_refused`]).
    fn write(&mut self, edits: Vec<OwnedEdit>) -> EditResult {
        let before = self.shared.queue().pushed_user;
        let shared = self.shared.clone();
        let taken = self.taken;
        let guard = std::mem::take(&mut self.guard_rich);
        let written = self.session.edit_shown(move |txn| {
            let (others, waiting) = {
                let q = shared.queue();
                if guard && q.pushed != taken {
                    shared.stale.store(true, Ordering::Relaxed);
                    return Err(dr_doc::DocError::NotInProfile("stale editor observation"));
                }
                let ops = q.events.iter().flat_map(|e| ops_of(&e.changes)).collect();
                (ops, q.events.len())
            };
            let mut merged = EditResult::default();
            for edit in convert::over(edits, others) {
                merged.merge(convert::apply_v3(txn, edit)?);
            }
            merged.waiting = waiting;
            Ok(merged)
        });
        // Merge interval 0: each of the author's commits is one item. Count
        // only the author's: an Agent's command may commit on the holder
        // while this edit waits in its queue. Counted whatever the answer:
        // what a refused edit wrote before it was refused is undone with it.
        let items = (self.shared.queue().pushed_user - before) as usize;
        self.refused = written.is_err();
        let mut result = written.unwrap_or_else(|e| {
            log::error!("dr-editor: edit of {} failed: {e}", self.doc_id);
            EditResult::default()
        });
        result.undo_items = items;
        result
    }

    /// Whether an undo or redo changed anything. An error says that nothing
    /// was done, and that the item is still there.
    fn history_step(&mut self, what: &str, done: Result<bool, WsError>) -> bool {
        self.refused = done.is_err();
        done.unwrap_or_else(|e| {
            log::error!("dr-editor: {what} in {} failed: {e}", self.doc_id);
            false
        })
    }

    pub fn doc_id(&self) -> &str {
        &self.doc_id
    }

    /// The holder's count of this document's events (see [`EventCount`]).
    pub(crate) fn event_count(&self) -> EventCount {
        EventCount(self.shared.clone())
    }

    /// Events the editor has taken, and so folded into what it shows.
    pub(crate) fn taken(&self) -> u64 {
        self.taken
    }

    pub fn session(&self) -> &ProseSession {
        &self.session
    }

    /// The session, for writers of the same document whose commits belong
    /// on the author's undo stack (a table's cells).
    pub fn shared_session(&self) -> Arc<ProseSession> {
        self.session.clone()
    }

    /// The holder's handle (reads on the holder thread).
    pub fn handle(&self) -> &DocHandle {
        &self.handle
    }

    /// Runs a read on the holder thread; flags a resync if the document has
    /// moved past what the editor took.
    fn read_on_holder<R: Send + 'static>(
        &self,
        f: impl FnOnce(&LoroDoc) -> R + Send + 'static,
    ) -> Option<R> {
        let shared = self.shared.clone();
        let taken = self.taken;
        let read = self.handle.read(move |doc| {
            if shared.queue().pushed != taken {
                shared.stale.store(true, Ordering::Relaxed);
            }
            f(doc)
        });
        match read {
            Ok(r) => Some(r),
            Err(e) => {
                log::error!("dr-editor: read of {} failed: {e}", self.doc_id);
                None
            }
        }
    }
}

fn subscribe(doc: &LoroDoc, shared: Arc<Shared>) -> Subscription {
    let text = doc.get_text(BODY);
    doc.subscribe(
        &text.id(),
        Arc::new(move |event| {
            let local = matches!(event.triggered_by, EventTriggerKind::Local);
            let mut changes = Vec::new();
            for diff in event.events {
                if let loro::event::Diff::Text(delta) = diff.diff {
                    changes.extend(delta.iter().map(change_of));
                }
            }
            if changes.is_empty() {
                return;
            }
            let mut q = shared.queue();
            if event.origin == ORIGIN_USER {
                q.pushed_user += 1;
            }
            q.events.push(SourceEvent {
                origin: event.origin.to_owned(),
                local,
                changes,
            });
            q.pushed += 1;
        }),
    )
}

impl ProseSource for SessionSource {
    fn read_all(&self) -> Vec<SourceParagraph> {
        self.read_on_holder(|doc| read_paragraphs(&doc.get_text(BODY).to_delta()))
            .unwrap_or_default()
    }

    fn read(&self, range: Range<usize>) -> Vec<SourceParagraph> {
        if range.is_empty() {
            return vec![SourceParagraph::default()];
        }
        self.read_on_holder(move |doc| {
            let delta = doc
                .get_text(BODY)
                .slice_delta(range.start, range.end, PosType::Unicode)
                .unwrap_or_default();
            read_paragraphs(&delta)
        })
        .unwrap_or_default()
    }

    fn take_events(&mut self) -> Vec<SourceEvent> {
        let mut q = self.shared.queue();
        self.taken = q.pushed;
        std::mem::take(&mut q.events)
    }

    fn resync(&mut self) -> Vec<SourceParagraph> {
        let shared = self.shared.clone();
        let read = self.handle.read(move |doc| {
            let mut q = shared.queue();
            q.events.clear();
            shared.stale.store(false, Ordering::Relaxed);
            (read_paragraphs(&doc.get_text(BODY).to_delta()), q.pushed)
        });
        match read {
            Ok((paragraphs, pushed)) => {
                self.taken = pushed;
                paragraphs
            }
            Err(e) => {
                log::error!("dr-editor: resync of {} failed: {e}", self.doc_id);
                Vec::new()
            }
        }
    }

    fn needs_resync(&mut self) -> bool {
        self.shared.stale.swap(false, Ordering::Relaxed)
    }

    fn edit(&mut self, edit: Edit<'_>, origin: &str) -> EditResult {
        let edit = OwnedEdit::from(edit);
        if origin != ORIGIN_USER {
            if self.foreign_writes {
                return self.write_foreign(edit, origin);
            }
            // Agents write through the workspace's commands; the editor only
            // sees their commits as events.
            log::warn!(
                "dr-editor: an edit with origin {origin:?} was not written; Agent writes go through the workspace's commands"
            );
            return EditResult::default();
        }
        self.write(vec![edit])
    }

    fn edit_batch(&mut self, edits: &[Edit<'_>], origin: &str) -> EditResult {
        if origin != ORIGIN_USER {
            // Tests and stand-ins only (see `edit`): one at a time.
            let mut merged = EditResult::default();
            for edit in edits {
                merged.merge(self.edit(edit.clone(), origin));
            }
            return merged;
        }
        // One `dr-doc` transaction, one commit, one item on the undo stack.
        self.write(edits.iter().cloned().map(OwnedEdit::from).collect())
    }

    fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    fn undo_item(&mut self) -> bool {
        let done = self.session.undo();
        self.history_step("undo", done)
    }

    fn redo_item(&mut self) -> bool {
        let done = self.session.redo();
        self.history_step("redo", done)
    }

    fn anchor(&self, range: Range<usize>) -> Option<Anchor> {
        self.read_on_holder(move |doc| Anchor::new(&doc.get_text(BODY), range))
            .flatten()
    }

    fn resolve(&self, anchor: &Anchor) -> Option<Resolved> {
        let anchor = anchor.clone();
        self.read_on_holder(move |doc| anchor.resolve(doc))
            .flatten()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
