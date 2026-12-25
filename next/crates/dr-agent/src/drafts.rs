//! Drafts (「草稿」): text the Agent and the author work on beside the book
//! before any of it goes in, kept with the conversation.
//!
//! - **There is no store of drafts.** A draft is what the conversation's own
//!   settled `write_draft` and `edit_draft` calls made of it ([`of`]), so it
//!   is synchronized, copied into a branch and gone with the conversation,
//!   and every device reads the same one.
//! - Its id (`d1`, `d2`, …) is unique in its conversation. Each write makes a
//!   revision; the last one is the draft.
//! - Nothing here changes the book. The author stores a draft as an entry,
//!   or asks the Agent to put it in with the ordinary writes.

use std::collections::HashMap;

use dr_model::DocId;
use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use dr_store::Library;
use dr_workspace::Actor;
use futures::{FutureExt as _, future::BoxFuture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Error, Result, ToolAccess, ToolCall, ToolContext, ToolDescriptor, ToolPolicy, tools::ToolOutput,
};

pub const WRITE_TOOL: &str = "write_draft";
pub const EDIT_TOOL: &str = "edit_draft";
pub const READ_TOOL: &str = "read_draft";

/// Longest title (characters).
pub const MAX_TITLE_CHARS: usize = 120;
/// Longest text (characters): a long chapter.
pub const MAX_TEXT_CHARS: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Draft {
    pub id: String,
    pub title: String,
    /// Markdown.
    pub text: String,
    /// From 1; one more with each write.
    pub revision: u32,
    /// The turn that wrote it last.
    pub session: String,
    pub turn: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    #[serde(default)]
    draft: Option<String>,
    title: String,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    draft: String,
    old_text: String,
    new_text: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    #[serde(default)]
    draft: Option<String>,
}

/// A draft tool's settled result names the draft it wrote.
#[derive(Debug, Deserialize, Serialize)]
struct Written {
    id: String,
    title: String,
    revision: u32,
}

/// The drafts of a conversation, the oldest first.
pub fn of(entries: &[ConversationEntry]) -> Vec<Draft> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut calls: HashMap<&str, (&str, &Value)> = HashMap::new();
    for entry in entries {
        match entry.kind {
            ConversationEntryKind::Assistant => {
                for (id, name, arguments) in crate::branch::calls(entry) {
                    if name == WRITE_TOOL || name == EDIT_TOOL {
                        calls.insert(id, (name, arguments));
                    }
                }
            }
            ConversationEntryKind::ToolResult if entry.payload["status"] == "success" => {
                let settled = entry.payload["call"]
                    .as_str()
                    .and_then(|call| calls.remove(call));
                let written = entry
                    .payload
                    .pointer("/output/draft")
                    .and_then(|w| serde_json::from_value::<Written>(w.clone()).ok());
                let (Some((name, arguments)), Some(written)) = (settled, written) else {
                    continue;
                };
                let known = drafts.iter().position(|d| d.id == written.id);
                let text = if name == WRITE_TOOL {
                    arguments["text"].as_str().map(str::to_owned)
                } else {
                    known.and_then(|at| {
                        let edit: Edit = serde_json::from_value(arguments.clone()).ok()?;
                        replaced(&drafts[at].text, &edit).ok()
                    })
                };
                let Some(text) = text else { continue };
                let draft = Draft {
                    id: written.id,
                    title: written.title,
                    text,
                    revision: written.revision,
                    session: entry.session.clone(),
                    turn: entry.turn,
                };
                match known {
                    Some(at) => drafts[at] = draft,
                    None => drafts.push(draft),
                }
            }
            _ => {}
        }
    }
    drafts
}

/// The draft a settled tool result wrote, by id.
pub fn written(output: &Value) -> Option<&str> {
    output.pointer("/draft/id")?.as_str()
}

fn replaced(text: &str, edit: &Edit) -> std::result::Result<String, &'static str> {
    if edit.old_text.is_empty() {
        return Err("old_text must not be empty");
    }
    match text.matches(edit.old_text.as_str()).count() {
        1 => Ok(text.replacen(edit.old_text.as_str(), &edit.new_text, 1)),
        0 => Err("old_text is not in the draft; read it again"),
        _ => Err("old_text is in the draft more than once; give more of the text around it"),
    }
}

pub fn write_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name: WRITE_TOOL.into(),
        revision: "draft-1".into(),
        description: "Write a draft (Markdown) kept with this conversation, outside the project; the author reads it beside the chat and can save it as an entry. `draft` replaces an existing one.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{
                "draft":{"type":"string"},
                "title":{"type":"string"},
                "text":{"type":"string"}
            },
            "required":["title","text"],
            "additionalProperties":false
        }),
        // Calls that write run one at a time, each after the last settled.
        access: ToolAccess::Write,
        policy: ToolPolicy::Local,
    }
}

pub fn edit_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name: EDIT_TOOL.into(),
        revision: "draft-1".into(),
        description: "Replace `old_text`, found exactly once in a draft, with `new_text`.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{
                "draft":{"type":"string"},
                "old_text":{"type":"string"},
                "new_text":{"type":"string"}
            },
            "required":["draft","old_text","new_text"],
            "additionalProperties":false
        }),
        access: ToolAccess::Write,
        policy: ToolPolicy::Local,
    }
}

pub fn read_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name: READ_TOOL.into(),
        revision: "draft-1".into(),
        description: "Read a draft, or list them all.".into(),
        input_schema: json!({
            "type":"object",
            "properties":{"draft":{"type":"string"}},
            "additionalProperties":false
        }),
        access: ToolAccess::Read,
        policy: ToolPolicy::Local,
    }
}

pub fn describe_tool(name: &str) -> Option<ToolDescriptor> {
    match name {
        WRITE_TOOL => Some(write_descriptor()),
        EDIT_TOOL => Some(edit_descriptor()),
        READ_TOOL => Some(read_descriptor()),
        _ => None,
    }
}

fn refused(code: &str, message: impl Into<String>) -> ToolOutput {
    ToolOutput::Error(json!({"error":{"code":code,"message":message.into()}}))
}

/// The drafts of the conversation `session` belongs to, as settled so far.
fn current(lib: &Library, session: &str) -> Result<Vec<Draft>> {
    let session = lib
        .agent_session(session)?
        .ok_or_else(|| Error::Tool("drafts belong to a conversation".into()))?;
    match DocId::parse(&session.conversation) {
        Ok(DocId::Conversation(id)) => Ok(of(&crate::rewind::conversation(lib, &id)?)),
        _ => Err(Error::Tool("drafts belong to a conversation".into())),
    }
}

/// Runs on a worker of its own: it reads the conversation's document.
pub fn execute_tool(
    context: ToolContext,
    call: ToolCall,
) -> BoxFuture<'static, Result<ToolOutput>> {
    async move {
        let (send, receive) = futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("agent-draft".into())
            .spawn(move || {
                let result = run(&context, call);
                drop(context);
                let _ = send.send(result);
            })
            .map_err(|e| Error::Tool(e.to_string()))?;
        receive
            .await
            .map_err(|_| Error::Tool("the draft worker stopped".into()))?
    }
    .boxed()
}

fn run(context: &ToolContext, call: ToolCall) -> Result<ToolOutput> {
    let Actor::Agent { session, .. } = &context.actor else {
        return Err(Error::Tool("drafts belong to the in-app Agent".into()));
    };
    let drafts = current(context.workspace().library(), session)?;
    let find = |id: &str| drafts.iter().find(|d| d.id == id);
    let unknown = || {
        let known: Vec<_> = drafts.iter().map(|d| &d.id).collect();
        refused(
            "not_found",
            format!("no such draft in this conversation; it has {known:?}"),
        )
    };
    let written = |id: &str, title: &str, revision: u32, text: &str| {
        ToolOutput::Value(json!({
            "draft":{"id":id,"title":title,"revision":revision},
            "characters":text.chars().count(),
        }))
    };
    let too_long = |text: &str| {
        (text.chars().count() > MAX_TEXT_CHARS).then(|| {
            refused(
                "too_long",
                format!("a draft holds at most {MAX_TEXT_CHARS} characters; split it"),
            )
        })
    };
    Ok(match call.name.as_str() {
        WRITE_TOOL => {
            let write: Write = match serde_json::from_value(call.arguments) {
                Ok(write) => write,
                Err(error) => return Ok(refused("invalid", error.to_string())),
            };
            let title = write.title.trim();
            if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
                return Ok(refused(
                    "invalid",
                    format!("a title has 1 to {MAX_TITLE_CHARS} characters"),
                ));
            }
            if write.text.trim().is_empty() {
                return Ok(refused("invalid", "a draft needs text"));
            }
            if let Some(refusal) = too_long(&write.text) {
                return Ok(refusal);
            }
            match write.draft.as_deref().map(str::trim) {
                None | Some("") => {
                    written(&format!("d{}", drafts.len() + 1), title, 1, &write.text)
                }
                Some(id) => match find(id) {
                    Some(draft) => written(id, title, draft.revision + 1, &write.text),
                    None => unknown(),
                },
            }
        }
        EDIT_TOOL => {
            let edit: Edit = match serde_json::from_value(call.arguments) {
                Ok(edit) => edit,
                Err(error) => return Ok(refused("invalid", error.to_string())),
            };
            let Some(draft) = find(&edit.draft) else {
                return Ok(unknown());
            };
            match replaced(&draft.text, &edit) {
                Ok(text) if text.trim().is_empty() => refused("invalid", "a draft needs text"),
                Ok(text) => match too_long(&text) {
                    Some(refusal) => refusal,
                    None => written(&draft.id, &draft.title, draft.revision + 1, &text),
                },
                Err(reason) => refused("no_match", reason),
            }
        }
        _ => {
            let read: Read = match serde_json::from_value(call.arguments) {
                Ok(read) => read,
                Err(error) => return Ok(refused("invalid", error.to_string())),
            };
            match read.draft.as_deref() {
                None => ToolOutput::Value(json!({
                    "drafts": drafts.iter().map(|d| json!({
                        "id":d.id,"title":d.title,"revision":d.revision,
                        "characters":d.text.chars().count(),
                    })).collect::<Vec<_>>()
                })),
                // Not under `draft`: that names what a call wrote.
                Some(id) => match find(id) {
                    Some(d) => ToolOutput::Value(json!({
                        "id":d.id,"title":d.title,"revision":d.revision,"text":d.text,
                    })),
                    None => unknown(),
                },
            }
        }
    })
}

#[cfg(test)]
mod tests;
