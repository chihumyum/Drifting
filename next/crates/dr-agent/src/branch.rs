//! A conversation begun from a point in another one: a branch (「分支」) the
//! author goes on with, or a side chat (「旁聊」) asked beside it.
//!
//! - **It is an ordinary conversation** with a document of its own: listed,
//!   synchronized, continued, renamed and deleted like any other. Nothing in
//!   the conversation it came from changes, and either outlives the other.
//! - **What it starts with** is a copy of the other's entries up to and with
//!   the turn it was begun at, their ids and sessions unchanged (an entry's
//!   id is unique within its document only), so the model reads the same
//!   history. After them stands one entry of kind [`ORIGIN_ENTRY_KIND`]
//!   ([`BranchOrigin`]): everything before it was copied, everything after
//!   it is the conversation's own. The copy and that entry are one write.
//! - **A side chat can be made an ordinary conversation** (「转为正式对话」,
//!   [`promote`]): a second origin entry at its end says so. The last such
//!   entry says what the conversation is, the first one where its own part
//!   begins.
//! - **A build that does not know the entry** keeps it, shows nothing for it
//!   and shows the conversation whole.
//! - **What stays behind**: journals, receipts and settlements of the copied
//!   turns. They are the other conversation's, on the device it ran on.

use std::collections::HashSet;

use dr_doc::conversation::{BorrowedConversation, EntryIndex};
use dr_model::DocId;
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use dr_model::id::{BookId, ConversationId};
use dr_store::{Library, OpenDoc, Origin};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

pub const ORIGIN_ENTRY_KIND: &str = "origin";

/// What the model is told in a side chat, beside the request
/// ([`crate::context::Contribution`]).
pub const SIDE_CHAT_NOTE: &str = "This is a side chat the author opened beside a longer conversation. The messages before the author's first message here were copied from that conversation as background: do not continue or repeat its work, and do not answer its open requests. Answer what the author asks here, briefly.";

/// Where a conversation was begun.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchOrigin {
    pub version: u32,
    pub conversation: ConversationId,
    /// The last turn copied.
    pub session: String,
    pub turn: u32,
    /// A side chat; a branch otherwise.
    pub side: bool,
    /// A side chat once, an ordinary conversation since ([`promote`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub promoted: bool,
    /// When this was written.
    pub created_ms: i64,
}

impl BranchOrigin {
    /// Whether the author began it to go on from another conversation's
    /// turn: neither a side chat nor one that was.
    pub fn is_branch(&self) -> bool {
        !self.side && !self.promoted
    }
}

/// What `entries` say of where their conversation was begun, and where the
/// part that is its own begins: at the entry after this place.
pub fn origin_of(entries: &[ConversationEntry]) -> Option<(usize, BranchOrigin)> {
    let mut origins = entries.iter().enumerate().filter_map(|(index, entry)| {
        (entry.kind.as_str() == ORIGIN_ENTRY_KIND && entry.payload["version"] == 1)
            .then(|| serde_json::from_value(entry.payload.clone()).ok())
            .flatten()
            .map(|origin| (index, origin))
    });
    let (at, first) = origins.next()?;
    Some((at, origins.next_back().map_or(first, |(_, last)| last)))
}

/// The entries a conversation begun at `at` (the whole of it when `None`)
/// starts with. A last message whose tool calls have no results yet (a run
/// still going) stays out with what came of it: no provider takes a call
/// without its result.
fn copied(entries: Vec<ConversationEntry>, at: Option<(&str, u32)>) -> Vec<ConversationEntry> {
    // The other's own origin says nothing about this one.
    let mut entries = entries;
    entries.retain(|e| e.kind.as_str() != ORIGIN_ENTRY_KIND);
    let end = match at {
        Some((session, turn)) => entries
            .iter()
            .rposition(|e| e.session == session && e.turn == turn)
            .map_or(0, |last| last + 1),
        None => entries.len(),
    };
    entries.truncate(end);
    if let Some(last) = entries
        .iter()
        .rposition(|e| e.kind == ConversationEntryKind::Assistant)
    {
        let answered: HashSet<&str> = entries[last..]
            .iter()
            .filter(|e| e.kind == ConversationEntryKind::ToolResult)
            .filter_map(|e| e.payload["call"].as_str())
            .collect();
        let open = entries[last].payload["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["call"]["id"].as_str())
            .any(|call| !answered.contains(call));
        if open {
            entries.truncate(last);
        }
    }
    entries
}

/// Begins a conversation of `book` from `from`, at the end of `at`'s turn or
/// at its end so far. Refused when there is nothing to begin from.
pub fn begin(
    lib: &Library,
    book: &BookId,
    from: &ConversationId,
    at: Option<(&str, u32)>,
    side: bool,
) -> Result<ConversationId> {
    let source = DocId::Conversation(from.clone()).to_string();
    let known = lib.doc_info(&source)?.is_some_and(|info| {
        info.kind == "conversation" && info.book_id.as_deref() == Some(book.as_str())
    });
    if !known {
        return Err(Error::Protocol(
            "the conversation to begin from is not in this book".into(),
        ));
    }
    let entries = copied(crate::rewind::conversation(lib, from)?, at);
    let Some(last) = entries.last() else {
        return Err(Error::Protocol("there is nothing to begin from yet".into()));
    };
    let id = ConversationId::new_v7();
    let origin = BranchOrigin {
        version: 1,
        conversation: from.clone(),
        session: last.session.clone(),
        turn: last.turn,
        side,
        promoted: false,
        created_ms: dr_store::now_ms(),
    };
    let marker = ConversationEntry {
        id: format!("{ORIGIN_ENTRY_KIND}:{id}"),
        session: last.session.clone(),
        turn: last.turn,
        kind: ConversationEntryKind::Other(ORIGIN_ENTRY_KIND.into()),
        payload: serde_json::to_value(&origin)?,
    };
    // An image this device does not hold stays a named image without bytes,
    // as in the conversation it came from.
    for image in entries
        .iter()
        .filter(|e| e.kind == ConversationEntryKind::User)
        .flat_map(|e| crate::images::payload_images(&e.payload))
        .flatten()
    {
        if let Some(bytes) = crate::images::read(lib, from, &image) {
            crate::images::put(lib, &id, &bytes)?;
        }
    }
    let genesis = dr_doc::conversation::genesis(&id);
    let handle = lib.open_doc(
        &DocId::Conversation(id.clone()).to_string(),
        OpenDoc::CreateIfMissing {
            kind: "conversation",
            book_id: Some(book.as_str()),
            genesis: &|doc| {
                doc.import(&genesis).expect("conversation genesis");
            },
        },
    )?;
    let own = id.clone();
    let (written, _) = handle.write(Origin::User, move |doc| {
        let mut index = EntryIndex::default();
        let conversation = BorrowedConversation::new(doc, &own)?;
        for entry in entries.iter().chain([&marker]) {
            conversation.append_indexed(&mut index, entry)?;
        }
        Ok::<_, dr_doc::DocError>(())
    })?;
    written?;
    Ok(id)
}

/// Makes the side chat `id` an ordinary conversation: the same one, with
/// what was said in it and what it was given of the other. The other does
/// not change. Nothing is written when it is no side chat (any more).
/// It may run meanwhile; the model is told so from its next request on.
pub fn promote(lib: &Library, id: &ConversationId) -> Result<()> {
    let handle = lib.open_doc(
        &DocId::Conversation(id.clone()).to_string(),
        OpenDoc::Existing,
    )?;
    let own = id.clone();
    let (written, _) = handle.write(Origin::User, move |doc| {
        let conversation = BorrowedConversation::new(doc, &own)?;
        let entries = conversation.entries()?;
        let (Some((_, origin)), Some(last)) = (origin_of(&entries), entries.last()) else {
            return Ok(());
        };
        if !origin.side {
            return Ok(());
        }
        let origin = BranchOrigin {
            side: false,
            promoted: true,
            created_ms: dr_store::now_ms(),
            ..origin
        };
        conversation.append(&ConversationEntry {
            id: format!("{ORIGIN_ENTRY_KIND}:{own}:promoted"),
            session: last.session.clone(),
            turn: last.turn,
            kind: ConversationEntryKind::Other(ORIGIN_ENTRY_KIND.into()),
            payload: serde_json::to_value(&origin).expect("an origin is plain data"),
        })?;
        Ok::<_, dr_doc::DocError>(())
    })?;
    written?;
    Ok(())
}

/// Whether `session` runs in a side chat.
pub fn is_side_chat(lib: &Library, session: &str) -> Result<bool> {
    let Some(session) = lib.agent_session(session)? else {
        return Ok(false);
    };
    let Ok(DocId::Conversation(id)) = DocId::parse(&session.conversation) else {
        return Ok(false);
    };
    Ok(origin_of(&crate::conversation(lib, &id)?).is_some_and(|(_, origin)| origin.side))
}

/// The tool calls of a message, by id, in order.
pub(crate) fn calls(entry: &ConversationEntry) -> impl Iterator<Item = (&str, &str, &Value)> {
    entry.payload["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| {
            let call = block.get("call")?;
            Some((
                call["id"].as_str()?,
                call["name"].as_str()?,
                call.get("arguments")?,
            ))
        })
}

#[cfg(test)]
mod tests;
