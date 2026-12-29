//! The editor's layer of undo (F4 builds on this): a prose session.
//!
//! An editor edits one prose document as the author and undoes only the
//! author's own typing (dr-doc's `ProseUndo`: merge interval 0, every origin
//! but `user` excluded; the editor groups bursts with the manager's hooks).
//! The author's commands on the same document (the command palette, the
//! Agent panel acting for the author, an object-level undo) commit with
//! [`crate::COMMAND_ORIGIN`], which the session's manager also leaves out:
//! they are undone through the journal ([`crate::Workspace::undo`]), and the
//! editor folds them in like anyone else's change.
//! Every edit, undo and redo is a write job on the document's holder, like a
//! command's, so it is one commit, persisted before its event, and the
//! workspace's events and caches see it. The undo manager watches the
//! holder's own document: an Agent's or a sync's change is a commit with
//! another origin, which the manager folds in like a remote change and never
//! undoes.
//!
//! This is the seam for F4: when gpui-prose's text source lands, `dr-editor`
//! implements it with a session (read through [`ProseSession::reader`],
//! subscribe through [`crate::Workspace::subscribe`], write through
//! [`ProseSession::edit`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use dr_doc::prose::{BorrowedProse, ProseReader, ProseTxn};
use dr_doc::undo::ProseUndo;
use dr_model::DocId;

use crate::error::{Result, WsError};
use crate::holder::{self, lock};
use crate::workspace::{Inner, ProseSlot, Workspace};

/// The author editing one prose document.
pub struct ProseSession {
    slot: Arc<ProseSlot>,
    undo: Arc<Mutex<ProseUndo>>,
    workspace: Weak<Inner>,
    /// The author's input method is composing in this document
    /// ([`Self::set_composing`]).
    composing: std::sync::atomic::AtomicBool,
}

impl Workspace {
    /// Open an editing session on prose document `doc` (`node:<id>`, …).
    pub fn prose_session(&self, doc: &str) -> Result<ProseSession> {
        let d = DocId::parse(doc).map_err(|e| WsError::invalid(e.to_string()))?;
        let slot = self.prose_slot(&d)?;
        // Made on the holder thread: the manager subscribes to the document.
        // Besides every origin but `user` (dr-doc's rule), it leaves out the
        // author's commands: the editor's Undo takes back the editor's own
        // steps, never a command run from elsewhere on this document.
        let undo = slot.handle.read(|doc| {
            let mut undo = ProseUndo::on(doc);
            undo.hooks()
                .add_exclude_origin_prefix(holder::COMMAND_ORIGIN);
            undo
        })?;
        let undo = Arc::new(Mutex::new(undo));
        {
            let mut editors = lock(&slot.editors);
            editors.retain(|e| e.strong_count() > 0);
            editors.push(Arc::downgrade(&undo));
        }
        Ok(ProseSession {
            slot,
            undo,
            workspace: Arc::downgrade(&self.inner),
            composing: std::sync::atomic::AtomicBool::new(false),
        })
    }
}

impl Drop for ProseSession {
    fn drop(&mut self) {
        self.set_composing(false);
    }
}

impl ProseSession {
    /// Whether the author's input method is composing in this document
    /// (marked text not yet confirmed; the editor says so). The links a
    /// switch turned on asks for wait until it is not
    /// ([`crate::autolink::backfill`]): nothing of anyone else's is written
    /// into the document under the marked text.
    pub fn set_composing(&self, on: bool) {
        use std::sync::atomic::Ordering;
        if self.composing.swap(on, Ordering::AcqRel) == on {
            return;
        }
        if let Some(inner) = self.workspace.upgrade() {
            inner.backfill.set_composing(&self.slot.doc, on);
        }
    }

    pub fn is_composing(&self) -> bool {
        self.composing.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Commit an author's multi-document edit without partial writes. Callers
    /// must validate their displayed versions inside `edit`, against the
    /// reserved copies. All sessions must be from one workspace and book.
    /// Never call a holder or command from `edit`. Failed guards, staging or
    /// persistence leave documents and all session undo histories unchanged.
    /// Existing single-document edit/undo behavior is unchanged.
    pub fn edit_atomic<R>(
        sessions: &[&ProseSession],
        edit: impl FnOnce(&BTreeMap<String, loro::LoroDoc>) -> Result<R>,
    ) -> Result<R> {
        let first = sessions
            .first()
            .ok_or_else(|| WsError::invalid("empty author edit"))?;
        if first.slot.book.is_none()
            || sessions.iter().any(|s| {
                s.slot.book != first.slot.book || !Weak::ptr_eq(&s.workspace, &first.workspace)
            })
        {
            return Err(WsError::invalid("author edit crosses workspace or book"));
        }
        let handles = sessions
            .iter()
            .map(|s| s.slot.handle.clone())
            .collect::<Vec<_>>();
        let book = first
            .slot
            .book
            .as_ref()
            .expect("validated book")
            .to_string();
        for session in sessions {
            session.take_turn();
        }
        // The new atomic author path installs local text events after its
        // one durable transaction. These sessions' managers record the
        // author step normally, preserving earlier Undo/Redo; another
        // editor's on one of the documents takes it as someone else's.
        dr_store::DocHandle::atomic_user(&handles, &book, edit, || {})
    }

    /// A read handle on the document (what the editor lays out).
    pub fn reader(&self) -> ProseReader {
        self.slot.reader.clone()
    }

    /// Verify that `asset` is recorded in this prose document's owning book
    /// (`MEDIA-AND-EMBED-ASSET-EXISTS`).
    pub fn ensure_asset(&self, asset: &dr_model::id::AssetId) -> Result<()> {
        let Some(book) = &self.slot.book else {
            return Err(WsError::invalid("canonical prose needs its owning book"));
        };
        let Some(inner) = self.workspace.upgrade() else {
            return Err(WsError::Internal("workspace is closed".into()));
        };
        let ws = Workspace { inner };
        let bs = ws.book_slot(book)?;
        if !bs.reader_v3.view().assets().iter().any(|a| &a.id == asset) {
            return Err(WsError::not_found("asset", asset.as_str()));
        }
        Ok(())
    }

    /// Set how the embedded image `embed` shows: its size, alignment and
    /// caption (`kernel-v5.md` §6). A PDF embed is a card and takes none of
    /// them (refused), nor does an embed whose file is not a live image.
    pub fn set_file_embed_look(
        &self,
        embed: &dr_model::id::EmbedId,
        look: &dr_doc::prose::FileEmbedLook,
    ) -> Result<()> {
        if look.size.as_ref().is_some_and(|s| !s.is_known())
            || look.align.as_ref().is_some_and(|a| !a.is_known())
        {
            return Err(WsError::invalid("unknown embed size or alignment"));
        }
        let asset = match self.reader().view().embed(embed) {
            Some(dr_doc::prose::EmbedView::Asset { asset: Some(a), .. }) => a,
            _ => return Err(WsError::not_found("file embed", embed.as_str())),
        };
        let Some(book) = &self.slot.book else {
            return Err(WsError::invalid("canonical prose needs its owning book"));
        };
        let Some(inner) = self.workspace.upgrade() else {
            return Err(WsError::Internal("workspace is closed".into()));
        };
        let ws = Workspace { inner };
        let kind = ws
            .book_slot(book)?
            .reader_v3
            .view()
            .asset_raw(&asset)
            .map(|a| a.kind);
        if kind != Some(dr_model::kind::AssetKind::Image) {
            return Err(WsError::invalid(
                "only an embedded image has a size, an alignment and a caption",
            ));
        }
        let (embed, look) = (embed.clone(), look.clone());
        self.edit(move |txn| txn.set_file_embed_look(&embed, &look))
    }

    /// Insert an asset embed at `at`, verifying first that `asset` is recorded
    /// in the owning book (`MEDIA-AND-EMBED-ASSET-EXISTS`).
    pub fn insert_asset_embed(
        &self,
        at: usize,
        id: &dr_model::id::EmbedId,
        asset: &dr_model::id::AssetId,
    ) -> Result<()> {
        self.ensure_asset(asset)?;
        let id = id.clone();
        let asset = asset.clone();
        self.edit(move |txn| {
            txn.insert_embed(at, &id, &dr_doc::prose::EmbedKind::Asset(asset))?;
            Ok(())
        })
    }

    /// One commit by the author.
    pub fn edit<R, F>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut ProseTxn<'_>) -> dr_doc::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let doc_id = self.slot.doc.clone();
        self.write(move |doc| {
            let b = BorrowedProse::new(doc, &doc_id)?;
            let mut txn = b.txn();
            Ok(f(&mut txn)?)
        })
    }

    /// [`Self::edit`], for the editor that shows this document. When the
    /// commit is made but cannot be stored just now (the disk is full), what
    /// `f` did is in the document all the same, and the holder stores it
    /// before it takes anything else: this answers with what `f` did, as the
    /// editor's caret and undo steps follow the document, and
    /// [`crate::WsEvent::SaveFailed`] says that it waits. While another
    /// program has the library it answers so without waiting for that
    /// program, and says [`crate::WsEvent::SaveWaits`]. An `Err` means `f`
    /// did not run, or refused.
    pub fn edit_shown<R, F>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut ProseTxn<'_>) -> dr_doc::Result<R> + Send + 'static,
        R: Clone + Send + 'static,
    {
        let doc_id = self.slot.doc.clone();
        self.write_shown(move |doc| {
            let b = BorrowedProse::new(doc, &doc_id)?;
            let mut txn = b.txn();
            Ok(f(&mut txn)?)
        })
    }

    /// What this editor writes next is its own step: the other editors open
    /// on this document (the chapter beside the whole-book view) take it as
    /// someone else's change, so each one's Undo takes back what was written
    /// in it, and never undoes another's Undo.
    fn take_turn(&self) {
        for undo in lock(&self.slot.editors).iter().filter_map(Weak::upgrade) {
            let own = Arc::ptr_eq(&undo, &self.undo);
            let mut undo = lock(&undo);
            match own {
                true => undo.hooks().resume(),
                false => undo.hooks().pause(),
            }
        }
    }

    /// The rule of [`Self::edit_shown`], for any write job.
    fn write_shown<R, F>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&loro::LoroDoc) -> Result<R> + Send + 'static,
        R: Clone + Send + 'static,
    {
        let done = Arc::new(Mutex::new(None));
        let kept = done.clone();
        self.take_turn();
        let result = holder::write_shown(&self.slot.handle, move |doc| {
            let r = f(doc)?;
            *lock(&kept) = Some(r.clone());
            Ok(r)
        });
        self.say_what_waits(&result);
        result.or_else(|e| match lock(&done).take() {
            Some(r) => {
                log::warn!("{}: an edit waits to be stored: {e}", self.slot.doc);
                Ok(r)
            }
            None => Err(e),
        })
    }

    fn write<R, F>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&loro::LoroDoc) -> Result<R> + Send + 'static,
        R: Send + 'static,
    {
        self.take_turn();
        let result = holder::write(&self.slot.handle, dr_store::Origin::User, None, f);
        self.say_what_waits(&result);
        result
    }

    /// An edit that is in the document and not stored: says so.
    fn say_what_waits<R>(&self, result: &Result<R>) {
        if let Err(e) = result
            && self.slot.handle.has_unpersisted()
            && let (Some(ws), Some(book)) = (self.workspace.upgrade(), self.slot.book.clone())
        {
            let event = match e {
                WsError::Store(e) if e.is_in_use_elsewhere() => crate::WsEvent::SaveWaits(book),
                _ => crate::WsEvent::SaveFailed(book),
            };
            crate::events::publish(&ws.bus, &event);
        }
    }

    /// Undo the author's last step; false when there is none. Like
    /// [`Self::edit_shown`], an `Err` means nothing was undone.
    pub fn undo(&self) -> Result<bool> {
        let um = self.undo.clone();
        self.write_shown(move |_| Ok(lock(&um).undo_step()?))
    }

    pub fn redo(&self) -> Result<bool> {
        let um = self.undo.clone();
        self.write_shown(move |_| Ok(lock(&um).redo_step()?))
    }

    pub fn can_undo(&self) -> bool {
        lock(&self.undo).can_undo()
    }

    pub fn can_redo(&self) -> bool {
        lock(&self.undo).can_redo()
    }
}
