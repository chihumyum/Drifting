//! Each external tool's level and the author's durable grants (M32, 作者
//! 2026-12-17; the 0.1 client's `AgentMcpToolPolicy` and
//! `agent_permission_grant`).
//!
//! - **Where**: on this device only, like the configuration: `local_state`
//!   scope [`SCOPE`], one row per book, server and tool ([`ToolRules`]),
//!   tied to the book (it goes when the book is purged). Never synced: in
//!   0.1, too, a grant was "an installation-local security decision".
//! - **Levels** ([`ToolLevel`]): 只读·自动 runs without asking; 只读·询问
//!   and 写入·询问 ask (with 仅这一次 / 本会话允许 / 本项目允许); 禁用 is
//!   left out of `mcp_search` and refused. A new tool is 写入·询问.
//! - **A grant** answers one exact call for good: this server's
//!   configuration revision, this tool's definition (name, description,
//!   schema), these arguments, this level, in one conversation (本会话) or
//!   the whole book (本项目). Anything else differs, it does not match.
//! - **Revoked** grants stay listed: by the author, when the tool's level
//!   changes, when the server's configuration is saved again (an edit, or
//!   turning it on or off) and when the server is removed.

use std::collections::BTreeMap;

use dr_store::Library;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::RemoteTool;

pub(super) const SCOPE: &str = "mcp.tools";

/// What a tool does and whether its calls ask (0.1's `{access, approval}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolLevel {
    /// 只读 · 自动 (`read:automatic`).
    AutoRead,
    /// 只读 · 询问 (`read:ask`).
    AskRead,
    /// 写入 · 询问 (`write:ask`), what a tool is until the author says.
    #[default]
    AskWrite,
    /// 禁用 (`deny`).
    Disabled,
}

impl ToolLevel {
    /// In the settings' order (0.1's).
    pub const ALL: [ToolLevel; 4] = [
        ToolLevel::AutoRead,
        ToolLevel::AskRead,
        ToolLevel::AskWrite,
        ToolLevel::Disabled,
    ];
    /// Whether a call asks the author (and can be granted for good).
    pub fn asks(self) -> bool {
        matches!(self, ToolLevel::AskRead | ToolLevel::AskWrite)
    }
}

/// How far a grant reaches (0.1's `session` and `project`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantScope {
    /// 本会话允许: this Agent conversation.
    Conversation { id: String },
    /// 本项目允许: every conversation of the book.
    Book,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevokeReason {
    /// The author took it back in the settings.
    Author,
    /// The tool's level changed.
    LevelChanged,
    /// The server's configuration was saved again.
    ConfigurationChanged,
    ServerRemoved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    pub at_ms: i64,
    pub reason: RevokeReason,
}

/// One durable answer of the author's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolGrant {
    pub id: String,
    pub scope: GrantScope,
    /// The tool's level when it was given.
    pub level: ToolLevel,
    /// The server's configuration revision ([`super::ServerInfo::revision`]).
    pub config: String,
    /// [`definition`] of the tool.
    pub definition: String,
    /// [`arguments`] of the call.
    pub arguments: String,
    pub created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked: Option<Revoked>,
}

impl ToolGrant {
    pub fn is_active(&self) -> bool {
        self.revoked.is_none()
    }
}

/// A tool's level and grants: one row of [`SCOPE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRules {
    pub server: String,
    pub tool: String,
    #[serde(default)]
    pub level: ToolLevel,
    #[serde(default)]
    pub grants: Vec<ToolGrant>,
}

/// What a call must be for a grant to answer it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub config: String,
    pub definition: String,
    pub arguments: String,
}

/// JSON with every object's keys in order, whatever map serde_json keeps.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), canonical(v)))
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

fn digest(value: &Value) -> String {
    let bytes = serde_json::to_vec(&canonical(value)).expect("serializable JSON");
    format!("{:x}", Sha256::digest(bytes))
}

/// A tool's definition as a grant binds it: stable across reconnects, not
/// across a change of its name, description or schema.
pub(super) fn definition(tool: &RemoteTool) -> String {
    digest(&serde_json::json!([
        tool.name,
        tool.description,
        tool.input_schema
    ]))
}

/// A call's arguments as a grant binds them.
pub(super) fn arguments(arguments: &Value) -> String {
    digest(arguments)
}

fn key(book: &str, server: &str, tool: &str) -> String {
    format!("{book}/{server}/{:x}", Sha256::digest(tool.as_bytes()))
}

/// Every tool's rules in `book`.
pub(super) fn list(lib: &Library, book: &str) -> crate::Result<Vec<ToolRules>> {
    lib.local_entries(SCOPE, Some(book))
        .map_err(|_| "MCP tool levels could not be read")?
        .into_iter()
        .map(|row| {
            serde_json::from_str(&row.value).map_err(|_| "invalid stored MCP tool level".into())
        })
        .collect()
}

/// Change one tool's rules in a transaction of its own; the book must still
/// be there. Returns the rules as stored.
pub(super) fn update(
    lib: &Library,
    book: &str,
    server: &str,
    tool: &str,
    change: impl FnOnce(&mut ToolRules) -> crate::Result<()>,
) -> crate::Result<ToolRules> {
    let mut outcome = Err::<ToolRules, String>("MCP tool level could not be saved".into());
    lib.local_write(|tx| {
        let stored: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM loro_doc WHERE doc_id = ?1 AND kind = 'book')",
            [format!("book:{book}")],
            |row| row.get(0),
        )?;
        if !stored {
            outcome = Err("MCP book is unavailable".into());
            return Ok(());
        }
        let key = key(book, server, tool);
        let mut rules = match tx.get_state(SCOPE, &key)? {
            Some(raw) => match serde_json::from_str::<ToolRules>(&raw) {
                Ok(rules) => rules,
                Err(_) => {
                    outcome = Err("invalid stored MCP tool level".into());
                    return Ok(());
                }
            },
            None => ToolRules {
                server: server.into(),
                tool: tool.into(),
                level: ToolLevel::default(),
                grants: Vec::new(),
            },
        };
        if let Err(error) = change(&mut rules) {
            outcome = Err(error);
            return Ok(());
        }
        let raw = serde_json::to_string(&rules).expect("serializable MCP tool level");
        tx.set_state(SCOPE, &key, &raw, Some(book))?;
        outcome = Ok(rules);
        Ok(())
    })
    .map_err(|_| "MCP tool level could not be saved")?;
    outcome
}

/// Revoke the active grants of every tool of `server`; returns the rules
/// that changed.
pub(super) fn revoke_server(
    lib: &Library,
    book: &str,
    server: &str,
    reason: RevokeReason,
    now_ms: i64,
) -> crate::Result<Vec<ToolRules>> {
    let mut changed = Vec::new();
    for rules in list(lib, book)?
        .into_iter()
        .filter(|r| r.server == server && r.grants.iter().any(ToolGrant::is_active))
    {
        changed.push(update(lib, book, server, &rules.tool, |rules| {
            revoke_all(rules, reason, now_ms);
            Ok(())
        })?);
    }
    Ok(changed)
}

pub(super) fn revoke_all(rules: &mut ToolRules, reason: RevokeReason, now_ms: i64) {
    for grant in rules.grants.iter_mut().filter(|g| g.is_active()) {
        grant.revoked = Some(Revoked {
            at_ms: now_ms,
            reason,
        });
    }
}

/// The active grant that answers this call, if any.
pub(super) fn matching<'a>(
    rules: &'a ToolRules,
    conversation: &str,
    binding: &Binding,
) -> Option<&'a ToolGrant> {
    rules.grants.iter().find(|grant| {
        grant.is_active()
            && grant.level == rules.level
            && grant.config == binding.config
            && grant.definition == binding.definition
            && grant.arguments == binding.arguments
            && match &grant.scope {
                GrantScope::Book => true,
                GrantScope::Conversation { id } => id == conversation,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn grant(scope: GrantScope, level: ToolLevel) -> ToolGrant {
        ToolGrant {
            id: "g".into(),
            scope,
            level,
            config: "config-1".into(),
            definition: "definition-1".into(),
            arguments: arguments(&json!({"query":"lighthouse","limit":3})),
            created_ms: 1,
            last_used_ms: None,
            revoked: None,
        }
    }

    fn binding() -> Binding {
        Binding {
            config: "config-1".into(),
            definition: "definition-1".into(),
            // The same arguments in another key order.
            arguments: arguments(
                &serde_json::from_str(r#"{"limit":3,"query":"lighthouse"}"#).unwrap(),
            ),
        }
    }

    #[test]
    fn a_grant_answers_only_the_exact_call_it_was_given_for() {
        let mut rules = ToolRules {
            server: "s".into(),
            tool: "t".into(),
            level: ToolLevel::AskWrite,
            grants: vec![grant(
                GrantScope::Conversation { id: "c1".into() },
                ToolLevel::AskWrite,
            )],
        };
        assert!(matching(&rules, "c1", &binding()).is_some());
        assert!(
            matching(&rules, "c2", &binding()).is_none(),
            "another conversation"
        );
        for changed in [
            Binding {
                config: "config-2".into(),
                ..binding()
            },
            Binding {
                definition: "definition-2".into(),
                ..binding()
            },
            Binding {
                arguments: arguments(&json!({"query":"lighthouse","limit":4})),
                ..binding()
            },
        ] {
            assert!(matching(&rules, "c1", &changed).is_none(), "{changed:?}");
        }
        rules.level = ToolLevel::AskRead;
        assert!(
            matching(&rules, "c1", &binding()).is_none(),
            "another level"
        );
        rules.level = ToolLevel::AskWrite;
        rules.grants[0].scope = GrantScope::Book;
        assert!(
            matching(&rules, "c2", &binding()).is_some(),
            "the whole book"
        );
        revoke_all(&mut rules, RevokeReason::Author, 5);
        assert!(matching(&rules, "c2", &binding()).is_none(), "revoked");
        assert_eq!(rules.grants.len(), 1, "a revoked grant stays listed");
    }

    #[test]
    fn a_tool_definition_is_its_words_and_schema_not_its_session_revision() {
        let tool = |revision: &str, description: &str| RemoteTool {
            name: "search".into(),
            description: description.into(),
            input_schema: json!({"type":"object"}),
            revision: revision.into(),
        };
        assert_eq!(
            definition(&tool("mcp-a", "d")),
            definition(&tool("mcp-b", "d"))
        );
        assert_ne!(
            definition(&tool("mcp-a", "d")),
            definition(&tool("mcp-a", "e"))
        );
    }
}
