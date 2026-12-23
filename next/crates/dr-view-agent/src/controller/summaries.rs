//! What the conversation list says of each conversation, kept between reads.
//!
//! The panel reads the list again at every change of any conversation, ten
//! times a second while a reply is streamed, and a conversation's line needs
//! its whole document and journals. So a line is kept until its own document
//! or one of its sessions changes. Measured 2026-12-23 on a development
//! build, 30 conversations of 8 streamed turns: 184 ms a read before, the
//! one running conversation's own read after.
//!
//! The library announces a change after it is committed. A line remembers
//! the count of changes seen before it was read, so one read while its
//! conversation changed is read again.

use std::collections::HashMap;

use dr_model::id::ConversationId;

use crate::state::{ChatSnapshot, MessageContent};

/// A conversation's line as its document and journals say it: the author's
/// own title and whether it runs now are the list's to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub title: String,
    pub message_count: usize,
    pub interrupted: bool,
    pub origin: Option<dr_agent::branch::BranchOrigin>,
}

impl Line {
    pub fn of(snapshot: &ChatSnapshot) -> Self {
        Self {
            title: snapshot
                .messages
                .iter()
                .find_map(|message| match &message.content {
                    MessageContent::User { text, .. } => Some(
                        text.lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .take(80)
                            .collect(),
                    ),
                    _ => None,
                })
                .unwrap_or_default(),
            message_count: snapshot.messages.len(),
            interrupted: snapshot
                .runs
                .iter()
                .any(|run| run.state == dr_agent::State::Interrupted),
            origin: snapshot.origin.clone(),
        }
    }
}

struct Kept {
    seen: u64,
    sessions: Vec<String>,
    line: Line,
}

#[derive(Default)]
pub(super) struct Summaries {
    seen: u64,
    /// When each document or session last changed, by `seen`.
    changed: HashMap<String, u64>,
    kept: HashMap<ConversationId, Kept>,
}

impl Summaries {
    /// A conversation document (`conversation:<id>`) or a session changed.
    pub fn change(&mut self, key: &str) {
        self.seen += 1;
        self.changed.insert(key.to_owned(), self.seen);
    }

    /// Take this before reading, and hand it to [`Self::keep`].
    pub fn seen(&self) -> u64 {
        self.seen
    }

    pub fn get(&self, id: &ConversationId, doc: &str, sessions: &[String]) -> Option<Line> {
        let kept = self.kept.get(id)?;
        let unchanged = |key: &str| self.changed.get(key).is_none_or(|at| *at <= kept.seen);
        (kept.sessions == sessions && unchanged(doc) && sessions.iter().all(|s| unchanged(s)))
            .then(|| kept.line.clone())
    }

    pub fn keep(&mut self, id: ConversationId, seen: u64, sessions: Vec<String>, line: Line) {
        self.kept.insert(
            id,
            Kept {
                seen,
                sessions,
                line,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(message_count: usize) -> Line {
        Line {
            title: String::new(),
            message_count,
            interrupted: false,
            origin: None,
        }
    }

    #[test]
    fn a_line_is_kept_until_its_own_document_or_session_changes() {
        let id = ConversationId::new_v7();
        let sessions = vec!["s1".to_owned(), "s2".to_owned()];
        let mut all = Summaries::default();
        assert_eq!(all.get(&id, "doc", &sessions), None);
        let seen = all.seen();
        all.keep(id.clone(), seen, sessions.clone(), line(1));
        all.change("another");
        assert_eq!(all.get(&id, "doc", &sessions), Some(line(1)));
        assert_eq!(all.get(&id, "doc", &sessions[..1]), None, "a new session");
        for key in ["doc", "s2"] {
            all.change(key);
            assert_eq!(all.get(&id, "doc", &sessions), None, "{key} changed");
            let seen = all.seen();
            all.keep(id.clone(), seen, sessions.clone(), line(2));
            assert_eq!(all.get(&id, "doc", &sessions), Some(line(2)));
        }
        // Changed while it was being read: what was read may be older.
        let seen = all.seen();
        all.change("s1");
        all.keep(id.clone(), seen, sessions.clone(), line(3));
        assert_eq!(all.get(&id, "doc", &sessions), None);
    }
}
