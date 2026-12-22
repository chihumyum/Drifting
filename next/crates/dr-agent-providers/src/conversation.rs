//! Hidden runtime records have a versioned wire projection. The synchronized
//! transcript itself stays untouched, including unknown extension records.

use std::borrow::Cow;

use dr_agent::DriverRequest;
use dr_agent::long_task::{CHECKPOINT_ENTRY_KIND, CONTINUATION_ENTRY_KIND};
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use serde_json::json;

use crate::{ProviderError, Result};

pub(crate) fn user_boundary(entry: &ConversationEntry) -> bool {
    entry.kind == ConversationEntryKind::User
        || (entry.kind.as_str() == CONTINUATION_ENTRY_KIND && entry.payload["version"] == 1)
}

/// A record that stays the same between the author's messages
/// (`dr_agent::context::Contribution::leading`), ahead of what changes.
pub(crate) fn leading(entry: &ConversationEntry) -> bool {
    entry.payload["leading"] == true
}

/// What the requests that can share a cached prompt have in common: the
/// conversation, which its leading records name. Every author message starts a
/// new session, so without such a record only one message's rounds share.
pub(crate) fn cache_scope(request: &DriverRequest) -> &str {
    request
        .conversation
        .first()
        .filter(|entry| entry.kind.as_str() == CONTINUATION_ENTRY_KIND && leading(entry))
        .map_or(&request.session, |entry| &entry.session)
}

pub(crate) fn project(entries: &[ConversationEntry]) -> Result<Cow<'_, [ConversationEntry]>> {
    if !entries.iter().any(|entry| {
        matches!(
            entry.kind.as_str(),
            CONTINUATION_ENTRY_KIND | CHECKPOINT_ENTRY_KIND
        )
    }) {
        return Ok(Cow::Borrowed(entries));
    }
    let mut projected = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry.kind.as_str() {
            CONTINUATION_ENTRY_KIND | CHECKPOINT_ENTRY_KIND if entry.payload["version"] != 1 => {
                return Err(ProviderError::protocol(
                    "unsupported runtime conversation record version",
                ));
            }
            CHECKPOINT_ENTRY_KIND => {}
            CONTINUATION_ENTRY_KIND => {
                let text = entry.payload["text"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .ok_or_else(|| ProviderError::protocol("invalid runtime continuation text"))?;
                let mut user = entry.clone();
                user.kind = ConversationEntryKind::User;
                user.payload = json!({"text":text});
                if leading(entry) {
                    user.payload["leading"] = true.into();
                }
                projected.push(user);
            }
            _ => projected.push(entry.clone()),
        }
    }
    Ok(Cow::Owned(projected))
}
