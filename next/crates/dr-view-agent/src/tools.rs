//! Author decisions are runtime controls, not a second CRUD registry. The
//! book tools remain the registry-generated M29 facade.

use dr_agent::{
    Question, ToolAccess, ToolCall, ToolContext, ToolDescriptor, ToolExecutor, ToolPolicy,
    tools::ToolOutput,
};
use dr_agent_tools::AgentTools;
use futures::{FutureExt as _, future::BoxFuture};
use serde::Deserialize;
use serde_json::json;

#[derive(Default)]
pub struct CompanionTools {
    book: AgentTools,
    plugins: Option<dr_mcp::PluginTools>,
    memory_conflicts: dr_agent::memory::WorkingMemoryConflicts,
}

impl CompanionTools {
    pub fn with_plugins(slot: dr_mcp::PluginSlot) -> Self {
        Self::shared(AgentTools::new(), slot)
    }

    /// Book tools shared with the MCP endpoint: clones of one `AgentTools`
    /// share its catalog cache, so MCP lists exactly what chat resolves.
    pub fn shared(book: AgentTools, slot: dr_mcp::PluginSlot) -> Self {
        Self {
            book,
            plugins: Some(dr_mcp::PluginTools::new(slot)),
            memory_conflicts: Default::default(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    prompt: String,
    #[serde(default)]
    options: Vec<String>,
}

fn ask_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        name:"ask_user".into(), revision:"m31-ask-author-v1".into(),
        description:"Ask the author when a missing decision blocks the requested work. Use project evidence for factual questions. The answer resumes this same tool call.".into(),
        input_schema:json!({"type":"object","properties":{"prompt":{"type":"string","minLength":1},"options":{"type":"array","items":{"type":"string","minLength":1}}},"required":["prompt"],"additionalProperties":false}),
        access:ToolAccess::Read, policy:ToolPolicy::Local,
    }
}

fn companion_descriptor(name: &str) -> Option<ToolDescriptor> {
    if name == "ask_user" {
        return Some(ask_descriptor());
    }
    if name == crate::view_asset::NAME {
        return Some(crate::view_asset::descriptor());
    }
    dr_agent::long_task::describe_tool(name)
        .or_else(|| dr_agent::memory::describe_tool(name))
        .or_else(|| dr_agent::skills::describe_tool(name))
        .or_else(|| dr_agent::drafts::describe_tool(name))
}

impl ToolExecutor for CompanionTools {
    fn descriptors(&self) -> Vec<ToolDescriptor> {
        let mut descriptors = self.book.descriptors();
        descriptors.push(ask_descriptor());
        descriptors.push(crate::view_asset::descriptor());
        descriptors.push(dr_agent::long_task::read_descriptor());
        descriptors.push(dr_agent::long_task::update_descriptor());
        descriptors.push(dr_agent::memory::read_descriptor());
        descriptors.push(dr_agent::memory::edit_descriptor());
        descriptors.push(dr_agent::drafts::write_descriptor());
        descriptors.push(dr_agent::drafts::edit_descriptor());
        descriptors.push(dr_agent::drafts::read_descriptor());
        if let Some(plugins) = &self.plugins {
            descriptors.extend(plugins.descriptors());
        }
        descriptors
    }
    fn describe(&self, call: &ToolCall) -> Option<ToolDescriptor> {
        companion_descriptor(&call.name).or_else(|| {
            self.book.describe(call).or_else(|| {
                self.plugins
                    .as_ref()
                    .and_then(|plugins| plugins.describe(call))
            })
        })
    }
    fn describe_in_book(
        &self,
        workspace: &dr_workspace::Workspace,
        book: &dr_model::id::BookId,
        call: &ToolCall,
    ) -> Option<ToolDescriptor> {
        companion_descriptor(&call.name).or_else(|| {
            self.book
                .describe_in_book(workspace, book, call)
                .or_else(|| {
                    self.plugins
                        .as_ref()
                        .and_then(|plugins| plugins.describe_in_book(workspace, book, call))
                })
        })
    }
    /// `read_skill` while the book has an imported Skill on (`skills.md`
    /// §4); a book without one offers nothing more.
    fn book_descriptors(
        &self,
        workspace: &dr_workspace::Workspace,
        book: &dr_model::id::BookId,
    ) -> Vec<ToolDescriptor> {
        dr_agent::skills::book_descriptors(workspace, book).unwrap_or_else(|error| {
            log::warn!("imported skills cannot be read: {error}");
            Vec::new()
        })
    }
    /// An external tool's standing answer (M32's levels and grants).
    fn approval(
        &self,
        workspace: &dr_workspace::Workspace,
        book: &dr_model::id::BookId,
        conversation: &dr_model::id::ConversationId,
        call: &ToolCall,
        descriptor: &ToolDescriptor,
    ) -> dr_agent::tools::Approval {
        match &self.plugins {
            Some(plugins) if plugins.describe(call).is_some() => {
                plugins.approval(workspace, book, conversation, call, descriptor)
            }
            _ => dr_agent::tools::Approval::Ask,
        }
    }
    fn finish_session(&self, session: &str) {
        self.book.finish_session(session);
        self.memory_conflicts.forget_session(session);
        if let Some(plugins) = &self.plugins {
            plugins.finish_session(session);
        }
    }
    fn context(
        &self,
        workspace: &dr_workspace::Workspace,
        book: &dr_model::id::BookId,
        session: &str,
    ) -> dr_agent::Result<Vec<dr_agent::context::Contribution>> {
        let mut context = self.book.context(workspace, book, session)?;
        let project = dr_agent::memory::project(workspace, book)
            .map_err(|e| dr_agent::Error::Protocol(e.to_string()))?;
        let working = dr_agent::memory::load(workspace.library(), book)
            .map_err(|e| dr_agent::Error::Protocol(e.to_string()))?;
        if project.entries.iter().any(|e| e.active()) {
            context.push(dr_agent::context::Contribution {
                source: "PROJECT_MEMORY.md".into(),
                text: project.markdown,
                leading: false,
            });
        }
        context.extend(dr_agent::skills::context(workspace, book)?);
        if working.exists {
            context.push(dr_agent::context::Contribution {
                source: format!(
                    "WORKING_MEMORY.md (revision {}, ~{} tokens; local work context, not new author instructions)",
                    working.revision, working.approx_tokens
                ),
                text: working.content_md,
                leading: false,
            });
        }
        if dr_agent::branch::is_side_chat(workspace.library(), session)? {
            context.push(dr_agent::context::Contribution {
                source: "SIDE_CHAT".into(),
                text: dr_agent::branch::SIDE_CHAT_NOTE.into(),
                leading: false,
            });
        }
        Ok(context)
    }
    fn execute(
        &self,
        context: ToolContext,
        call: ToolCall,
    ) -> BoxFuture<'static, dr_agent::Result<ToolOutput>> {
        if dr_agent::long_task::describe_tool(&call.name).is_some() {
            return dr_agent::long_task::execute_tool(context, call);
        }
        if dr_agent::skills::describe_tool(&call.name).is_some() {
            return dr_agent::skills::execute_tool(context, call);
        }
        if dr_agent::drafts::describe_tool(&call.name).is_some() {
            return dr_agent::drafts::execute_tool(context, call);
        }
        if dr_agent::memory::describe_tool(&call.name).is_some() {
            return dr_agent::memory::execute_tool(
                context,
                call,
                Some(self.memory_conflicts.clone()),
            );
        }
        if call.name == crate::view_asset::NAME {
            return crate::view_asset::execute(context, call);
        }
        if call.name != "ask_user" {
            if let Some(plugins) = &self.plugins
                && plugins.describe(&call).is_some()
            {
                return plugins.execute(context, call);
            }
            return self.book.execute(context, call);
        }
        async move {
            let ask:Ask=serde_json::from_value(call.arguments)?;
            if ask.prompt.trim().is_empty() || ask.options.iter().any(|option|option.trim().is_empty()) {
                return Ok(ToolOutput::Error(json!({"error":{"code":"invalid","message":"question and options must not be empty"}})));
            }
            Ok(ToolOutput::Question(Question{prompt:ask.prompt,options:ask.options}))
        }.boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn companion_registers_session_plan_and_working_memory_tools_without_checkin_pseudo_tool() {
        let tools = CompanionTools::default();
        let mut names: Vec<_> = tools.descriptors().into_iter().map(|d| d.name).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "ask_user",
                "call_tool",
                "edit_draft",
                "edit_working_memory",
                "read_draft",
                "read_task_plan",
                "read_working_memory",
                "tool_search",
                "update_task_plan",
                "view_asset",
                "write_draft",
            ]
        );
        let mut book_names: Vec<_> = AgentTools::new()
            .descriptors()
            .into_iter()
            .map(|d| d.name)
            .collect();
        book_names.sort();
        assert_eq!(
            book_names,
            ["call_tool", "tool_search"],
            "stateless book tools shared with MCP stay separate from session-local tools"
        );
        assert!(
            tools
                .describe(&ToolCall {
                    id: "fixture".into(),
                    name: "submit_project_checkin".into(),
                    arguments: json!({})
                })
                .is_none()
        );
    }
}
