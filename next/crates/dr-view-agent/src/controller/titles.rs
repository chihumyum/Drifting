//! What a conversation is called (作者 2026-12-24), first that there is:
//!
//! 1. the name the author gave it ([`TITLE_SCOPE`]);
//! 2. the title its model made once the author had said what it is about
//!    ([`dr_agent::title`]), or, in a branch, the title of the conversation
//!    it was begun from until it gets its own ([`MADE_SCOPE`]);
//! 3. the first line of the author's first message.
//!
//! All of it is this device's, as the author's names always were. A
//! conversation without 1 and without a title of its own is asked about
//! after each message the author sends, until its model names it; a branch
//! starts without one of its own, so it is asked about again.

use dr_agent::{Cancellation, Provider, RunConfig, title};
use serde::{Deserialize, Serialize};

use super::*;
use crate::state::MessageContent;

/// What [`Made`] is kept under.
pub(super) const MADE_SCOPE: &str = "agent.conversation_made_title";

/// A title no author typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Made {
    pub title: String,
    /// It is not its own: the title of the conversation this one was begun
    /// from, or a side chat's first question.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inherited: bool,
}

/// The titles of a book's conversations, by conversation.
pub(super) struct Titles {
    named: HashMap<String, String>,
    made: HashMap<String, Made>,
}

impl Titles {
    pub fn of(lib: &dr_store::Library, book: &BookId) -> Result<Self, String> {
        let entries = |scope| {
            lib.local_entries(scope, Some(book.as_str()))
                .map_err(string)
        };
        Ok(Self {
            named: entries(TITLE_SCOPE)?
                .into_iter()
                .filter(|entry| !entry.value.trim().is_empty())
                .map(|entry| (entry.key, entry.value))
                .collect(),
            made: entries(MADE_SCOPE)?
                .into_iter()
                .filter_map(|entry| Some((entry.key, serde_json::from_str(&entry.value).ok()?)))
                .collect(),
        })
    }

    /// Whether the author named it.
    pub fn is_named(&self, id: &ConversationId) -> bool {
        self.named.contains_key(id.as_str())
    }

    pub fn get(&self, id: &ConversationId) -> Option<&str> {
        self.named
            .get(id.as_str())
            .or_else(|| self.made.get(id.as_str()).map(|made| &made.title))
            .map(String::as_str)
    }

    /// Whether its model is still to name it.
    fn is_wanted(&self, id: &ConversationId) -> bool {
        !self.is_named(id) && self.made.get(id.as_str()).is_none_or(|made| made.inherited)
    }
}

pub(super) fn keep(
    lib: &dr_store::Library,
    book: &BookId,
    id: &ConversationId,
    made: &Made,
) -> Result<(), String> {
    let value = serde_json::to_string(made).map_err(string)?;
    lib.local_set(MADE_SCOPE, id.as_str(), &value, Some(book.as_str()))
        .map_err(string)
}

/// The place of a conversation being named, given back at the end.
struct Naming {
    controller: AgentController,
    lease: ReadLease,
    id: ConversationId,
    cancel: Cancellation,
}

impl Drop for Naming {
    fn drop(&mut self) {
        self.controller
            .inner
            .state
            .lock()
            .expect("Agent service")
            .naming
            .remove(&self.id);
    }
}

impl AgentController {
    /// Whether conversations are named by their models. The application
    /// turns it on; a scripted driver would answer out of turn.
    pub fn set_titles_enabled(&self, enabled: bool) {
        self.inner
            .state
            .lock()
            .expect("Agent service")
            .titles_enabled = enabled;
    }

    /// Whether a conversation is being named now.
    pub fn is_naming(&self) -> bool {
        !self
            .inner
            .state
            .lock()
            .expect("Agent service")
            .naming
            .is_empty()
    }

    /// The author sent a message in `id`: names the conversation, beside the
    /// turn, when it has no title yet. With a model on the author's own
    /// machine, after it: that one answers a request at a time, and the
    /// author's comes first.
    pub(super) fn name_conversation(
        &self,
        book: BookId,
        id: ConversationId,
        config: RunConfig,
        turn: Completion,
    ) {
        let naming = {
            let mut state = self.inner.state.lock().expect("Agent service");
            let Some(resources) = state.resources.clone().filter(|_| state.titles_enabled) else {
                return;
            };
            if state.naming.contains_key(&id) {
                return;
            }
            let cancel = Cancellation::default();
            state.naming.insert(id.clone(), cancel.clone());
            resources.reads.enter();
            Naming {
                controller: self.clone(),
                lease: ReadLease {
                    tracker: resources.reads.clone(),
                    resources: Some(resources),
                },
                id,
                cancel,
            }
        };
        let spawned = std::thread::Builder::new()
            .name("agent-title".into())
            .spawn(move || {
                if config.route.provider == Provider::Local {
                    let _ = futures::executor::block_on(turn);
                }
                if let Err(error) = naming.name(&book, &config) {
                    // The first line stays; the next message asks again.
                    log::info!("a conversation was not named: {error}");
                }
            });
        if let Err(error) = spawned {
            log::warn!("a conversation could not be named: {error}");
        }
    }
}

impl Naming {
    fn name(&self, book: &BookId, config: &RunConfig) -> Result<(), String> {
        let resources = self.lease.resources();
        let lib = resources.workspace.library();
        if self.cancel.is_cancelled() || !Titles::of(lib, book)?.is_wanted(&self.id) {
            return Ok(());
        }
        let said: Vec<title::Said> = read_snapshot(resources, book, &self.id)?
            .messages
            .iter()
            .filter_map(|message| match &message.content {
                MessageContent::User { text, .. } => Some(title::Said {
                    author: true,
                    text: text.clone(),
                }),
                MessageContent::Assistant { message } => Some(title::Said {
                    author: false,
                    text: message
                        .blocks
                        .iter()
                        .filter_map(|block| match block {
                            dr_agent::ContentBlock::Text { text, .. } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                }),
                _ => None,
            })
            .collect();
        let Some(request) = title::request(config, self.id.as_str(), &said) else {
            return Ok(());
        };
        let asked = title::ask(resources.driver.as_ref(), request, self.cancel.clone());
        let Some(title) = futures::executor::block_on(asked).map_err(string)? else {
            return Ok(());
        };
        keep(
            lib,
            book,
            &self.id,
            &Made {
                title,
                inherited: false,
            },
        )
    }
}
