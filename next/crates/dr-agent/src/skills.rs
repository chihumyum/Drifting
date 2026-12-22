//! Imported Skills for the in-app Agent (`docs/rust-rewrite/skills.md` §4,
//! §7): the short list each request carries, the `read_skill` tool, and the
//! Skills an author names with a message.
//!
//! Only the Skills on in the book count. When none is, neither the list nor
//! the tool is offered, so a book without Skills costs no context. External
//! Agents (MCP) have their own Skills and see neither.

use dr_model::id::{BookId, SkillId};
use dr_workspace::Workspace;
use dr_workspace::commands::v3::skill::{StoredSkill, skills_on};
use futures::{FutureExt, channel::oneshot, future::BoxFuture};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Error, Result, ToolAccess, ToolContext, ToolDescriptor, ToolPolicy, context::Contribution,
    tools::ToolOutput,
};

pub const READ_TOOL: &str = "read_skill";
/// The list's source line in the request's local context.
pub const CONTEXT_SOURCE: &str = "IMPORTED_SKILLS (on in this project; read_skill opens one)";
/// At most this many Skills are listed; the rest are named by `read_skill`.
pub const MAX_LISTED: usize = 30;
/// A description longer than this many characters is cut in the list.
pub const DESCRIPTION_CHARS: usize = 200;
/// The last line of the Skill list: a Skill written for another Agent may
/// name scripts or files that were not imported (`skills.md` §1).
pub const SCRIPTS_NOTE: &str = "A skill's scripts and files may not have been imported: say so rather than pretend to run them.\n";

/// A Skill the author named with a message (the composer's `/`): the
/// runtime reads it before the model is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedSkill {
    pub id: SkillId,
    /// Its name when it was picked, shown in the author's message.
    pub name: String,
}

/// The Skills an author message's payload names (`Event::UserMessage`'s
/// `skills`), in order; none in a message without them.
pub fn payload_skills(payload: &Value) -> Vec<NamedSkill> {
    payload
        .get("skills")
        .and_then(|skills| serde_json::from_value(skills.clone()).ok())
        .unwrap_or_default()
}

pub fn read_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name: READ_TOOL.into(),
        revision: "skills-read-v1".into(),
        description: "Read an imported skill on in this project. Without name: every one, name and description. With name: its instructions, its attached files' paths and the paths of files not imported. With name and file: that attached file.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "minLength": 1},
                "file": {"type": "string", "minLength": 1}
            },
            "additionalProperties": false
        }),
        access: ToolAccess::Read,
        policy: ToolPolicy::Local,
    }
}

pub fn describe_tool(name: &str) -> Option<ToolDescriptor> {
    (name == READ_TOOL).then(read_descriptor)
}

/// `read_skill` while `book` has a Skill on; nothing otherwise.
pub fn book_descriptors(workspace: &Workspace, book: &BookId) -> Result<Vec<ToolDescriptor>> {
    Ok(
        if skills_on(workspace, book).map_err(tool_error)?.is_empty() {
            Vec::new()
        } else {
            vec![read_descriptor()]
        },
    )
}

/// The list of the Skills on in `book`; `None` when no Skill is.
pub fn context(workspace: &Workspace, book: &BookId) -> Result<Option<Contribution>> {
    Ok(contribution(
        &skills_on(workspace, book).map_err(tool_error)?,
    ))
}

/// One line per Skill, the newest first: its name and its description, cut
/// at [`DESCRIPTION_CHARS`]. Past [`MAX_LISTED`], a last line says how many
/// there are and how to see them all.
pub fn contribution(skills: &[StoredSkill]) -> Option<Contribution> {
    if skills.is_empty() {
        return None;
    }
    let mut text = String::new();
    for skill in skills.iter().take(MAX_LISTED) {
        text.push_str(&format!(
            "- {}: {}\n",
            skill.value.name,
            cut(&one_line(&skill.value.description), DESCRIPTION_CHARS)
        ));
    }
    if skills.len() > MAX_LISTED {
        text.push_str(&format!(
            "({} skills are on; {MAX_LISTED} are listed. read_skill without a name lists them all.)\n",
            skills.len()
        ));
    }
    text.push_str(SCRIPTS_NOTE);
    Some(Contribution {
        source: CONTEXT_SOURCE.into(),
        text,
        leading: false,
    })
}

fn one_line(s: &str) -> String {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn cut(s: &str, chars: usize) -> String {
    match s.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_owned(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    file: Option<String>,
}

fn error_output(code: &str, message: &str) -> ToolOutput {
    ToolOutput::Error(json!({"error": {"code": code, "message": message}}))
}

/// `read_skill` over the Skills on in the book (`skills`, the newest first).
/// A name that is not one of them, removed, off or never imported, is the
/// same "no such skill".
pub fn read(skills: &[StoredSkill], arguments: Value) -> ToolOutput {
    let input: ReadInput = match serde_json::from_value(arguments) {
        Ok(input) => input,
        Err(error) => return error_output("invalid", &error.to_string()),
    };
    let Some(name) = input.name.as_deref().map(str::trim) else {
        if input.file.is_some() {
            return error_output("invalid", "file needs the skill's name");
        }
        return ToolOutput::Value(json!({
            "skills": skills
                .iter()
                .map(|s| json!({"name": s.value.name, "description": s.value.description}))
                .collect::<Vec<_>>()
        }));
    };
    let Some(skill) = skills.iter().find(|s| s.value.name == name).or_else(|| {
        skills
            .iter()
            .find(|s| s.value.name.to_lowercase() == name.to_lowercase())
    }) else {
        return error_output("not_found", "no such skill");
    };
    let value = &skill.value;
    let Some(path) = input.file.as_deref() else {
        return ToolOutput::Value(json!({
            "name": value.name,
            "description": value.description,
            "instructions": value.body,
            "files": value.files.iter().map(|f| &f.path).collect::<Vec<_>>(),
            "not_imported": value.left_out,
        }));
    };
    match value.file(path) {
        Some(file) => ToolOutput::Value(json!({
            "name": value.name,
            "file": file.path,
            "text": file.text,
        })),
        None if value.left_out.iter().any(|p| p == path) => error_output(
            "not_imported",
            "this file was not imported with the skill; only its path is known",
        ),
        None => error_output("not_found", "no such file in this skill"),
    }
}

pub fn execute_tool(
    context: ToolContext,
    call: crate::ToolCall,
) -> BoxFuture<'static, Result<ToolOutput>> {
    async move {
        let (tx, rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("dr-agent-skill-tool".into())
            .spawn(move || {
                let outcome = if context.cancellation.is_cancelled() {
                    Ok(error_output("cancelled", "cancelled before tool entry"))
                } else {
                    skills_on(context.workspace(), &context.book)
                        .map(|skills| read(&skills, call.arguments))
                        .map_err(tool_error)
                };
                drop(context);
                let _ = tx.send(outcome);
            })
            .map_err(|e| Error::Tool(e.to_string()))?;
        rx.await
            .map_err(|_| Error::Tool("skill worker panicked".into()))?
    }
    .boxed()
}

/// The current name of each Skill the author named that is still on in
/// `book`; one no longer on keeps the name it was picked by (`read_skill`
/// then answers that there is no such skill).
pub fn current_names(workspace: &Workspace, book: &BookId, named: &[NamedSkill]) -> Vec<String> {
    let on = skills_on(workspace, book).unwrap_or_default();
    named
        .iter()
        .map(|n| {
            on.iter()
                .find(|s| s.id == n.id)
                .map_or_else(|| n.name.clone(), |s| s.value.name.clone())
        })
        .collect()
}

/// What the request shows of the runtime's own `read_skill` results, inside
/// the author's message they belong to (`context`, the fold).
pub(crate) fn folded_result(status: &Value, output: &Value) -> String {
    format!(
        "\n\n[The author named a skill for this message; it was read for you with read_skill ({}):]\n{}",
        status.as_str().unwrap_or("error"),
        output
    )
}

fn tool_error(error: dr_workspace::WsError) -> Error {
    Error::Tool(error.to_string())
}

#[cfg(test)]
mod tests;
