//! Taking a conversation back to the end of one of its turns (「撤回到这里」),
//! and taking that back (「恢复」).
//!
//! - **The record only grows.** Both are one entry of kind
//!   [`REWIND_ENTRY_KIND`] at its end: the first names the last entry that
//!   stays, the second the first one. [`shown`] reads the record with them:
//!   what was taken back is in it no more, for the transcript, the model's
//!   next request, a branch begun afterwards and the conversation's drafts
//!   alike.
//! - **Only the conversation goes back.** What the Agent wrote in the book in
//!   the turns taken back stays, with its place in the entries' own history.
//! - **A build that does not know the entry** keeps it, shows nothing for it
//!   and shows the conversation whole.

use std::collections::HashSet;

use dr_doc::conversation::BorrowedConversation;
use dr_model::DocId;
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use dr_model::id::{ConversationId, new_uuid_v7};
use dr_store::{Library, OpenDoc, Origin};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, branch::ORIGIN_ENTRY_KIND};

pub const REWIND_ENTRY_KIND: &str = "rewind";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Rewind {
    version: u32,
    #[serde(flatten)]
    what: What,
    created_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    /// The entry after which nothing stays.
    To(String),
    /// The rewind that no longer counts.
    Restores(String),
}

fn read(entry: &ConversationEntry) -> Option<What> {
    (entry.kind.as_str() == REWIND_ENTRY_KIND && entry.payload["version"] == 1)
        .then(|| serde_json::from_value::<Rewind>(entry.payload.clone()).ok())
        .flatten()
        .map(|rewind| rewind.what)
}

/// A conversation as it is now.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub entries: Vec<ConversationEntry>,
    /// The last rewind, while nothing was said after it.
    pub rewound: Option<Rewound>,
}

/// What a rewind took back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rewound {
    /// Its entry.
    pub id: String,
    /// The turns (session, turn) taken back, the first one first.
    pub turns: Vec<(String, u32)>,
}

/// `entries` without what was taken back.
pub fn shown(entries: Vec<ConversationEntry>) -> Shown {
    let restored: HashSet<String> = entries
        .iter()
        .filter_map(|entry| match read(entry)? {
            What::Restores(id) => Some(id),
            What::To(_) => None,
        })
        .collect();
    let mut now = Shown::default();
    for entry in entries {
        if entry.kind.as_str() != REWIND_ENTRY_KIND {
            if entry.kind.as_str() != ORIGIN_ENTRY_KIND {
                now.rewound = None;
            }
            now.entries.push(entry);
            continue;
        }
        let Some(What::To(to)) = read(&entry).filter(|_| !restored.contains(&entry.id)) else {
            continue;
        };
        // One that names an entry this record does not have changes nothing.
        let Some(at) = now.entries.iter().position(|kept| kept.id == to) else {
            continue;
        };
        let gone = now.entries.split_off(at + 1);
        let mut turns: Vec<(String, u32)> = Vec::new();
        for entry in gone {
            // Where the conversation was begun is no part of what was said.
            if entry.kind.as_str() == ORIGIN_ENTRY_KIND {
                now.entries.push(entry);
            } else if !turns
                .iter()
                .any(|(session, turn)| *session == entry.session && *turn == entry.turn)
            {
                turns.push((entry.session, entry.turn));
            }
        }
        if !turns.is_empty() {
            now.rewound = Some(Rewound {
                id: entry.id,
                turns,
            });
        }
    }
    now
}

/// The conversation `id` as it is now, without opening a writer.
pub fn conversation(lib: &Library, id: &ConversationId) -> Result<Vec<ConversationEntry>> {
    Ok(shown(crate::conversation(lib, id)?).entries)
}

/// Takes the conversation `id` back to the end of the turn `at`; nothing is
/// written when that is its end already. Not while it runs: the caller sees
/// to that.
pub fn rewind(lib: &Library, id: &ConversationId, at: (&str, u32)) -> Result<()> {
    let (session, turn) = (at.0.to_owned(), at.1);
    write(lib, id, move |now| {
        let last = |entry: &&ConversationEntry| entry.kind.as_str() != ORIGIN_ENTRY_KIND;
        let to = now
            .entries
            .iter()
            .rev()
            .filter(last)
            .find(|entry| entry.session == session && entry.turn == turn)
            .ok_or_else(|| Error::Protocol("the turn is not in this conversation".into()))?;
        let end = now.entries.iter().rev().find(last);
        Ok((end.map(|end| &end.id) != Some(&to.id)).then(|| What::To(to.id.clone())))
    })
}

/// Takes back the rewind `rewound`, the last one; nothing is written when
/// something was said since.
pub fn restore(lib: &Library, id: &ConversationId, rewound: &str) -> Result<()> {
    let rewound = rewound.to_owned();
    write(lib, id, move |now| {
        let last = now.rewound.as_ref().is_some_and(|last| last.id == rewound);
        Ok(last.then(|| What::Restores(rewound.clone())))
    })
}

fn write(
    lib: &Library,
    id: &ConversationId,
    what: impl FnOnce(&Shown) -> Result<Option<What>> + Send + 'static,
) -> Result<()> {
    let handle = lib.open_doc(
        &DocId::Conversation(id.clone()).to_string(),
        OpenDoc::Existing,
    )?;
    let own = id.clone();
    let (written, _) = handle.write(Origin::User, move |doc| {
        let conversation = BorrowedConversation::new(doc, &own)?;
        let now = shown(conversation.entries()?);
        let Some(what) = what(&now)? else {
            return Ok(());
        };
        let Some(last) = now.entries.last() else {
            return Ok(());
        };
        let rewind = Rewind {
            version: 1,
            what,
            created_ms: dr_store::now_ms(),
        };
        conversation.append(&ConversationEntry {
            id: format!("{REWIND_ENTRY_KIND}:{}", new_uuid_v7()),
            session: last.session.clone(),
            turn: last.turn,
            kind: ConversationEntryKind::Other(REWIND_ENTRY_KIND.into()),
            payload: serde_json::to_value(&rewind)?,
        })?;
        Ok::<_, Error>(())
    })?;
    written
}

#[cfg(test)]
mod tests;
