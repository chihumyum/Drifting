//! What went wrong, in the author's language. The words of a provider, of
//! the library and of the MCP client are English and for the log.
use super::*;

use dr_agent::{ModelErrorCategory as Category, ToolCall, ToolResult};
use dr_i18n::keys::agent_errors as said;

/// Why a run ended, under its answer.
pub(super) fn run_failure(run: &RunSnapshot, error: &str, cx: &App) -> SharedString {
    let key = match run.model_failure.as_ref().map(|failure| failure.category) {
        // The consent was taken back while it ran.
        Some(Category::Consent) => dr_i18n::keys::ai_consent::NOT_AGREED,
        Some(Category::Authentication) => said::AUTHENTICATION,
        Some(Category::Balance) => said::BALANCE,
        Some(Category::Quota) => said::QUOTA,
        Some(Category::Network) => said::NETWORK,
        Some(Category::Service) => said::SERVICE,
        Some(Category::Unsupported) => said::UNSUPPORTED,
        Some(Category::InvalidResponse) => said::INVALID,
        Some(Category::Length) => said::LENGTH,
        Some(Category::TooLong) => said::TOO_LONG,
        Some(Category::Refused) => said::REFUSED,
        Some(Category::Region) => said::REGION,
        Some(Category::Cancelled) | None => return failure(error, cx),
    };
    t(cx, key)
}

/// An error that names no kind: a full disk is told apart, and a run that
/// is over (its book was put in Recently Deleted while it wrote).
pub(super) fn failure(error: &str, cx: &App) -> SharedString {
    let lower = error.to_lowercase();
    let full = [
        "disk is full",
        "no space left",
        "not enough space on the disk",
    ];
    if full.iter().any(|words| lower.contains(words)) {
        return t(cx, said::DISK_FULL);
    }
    if error == dr_agent::Error::Closed.to_string() {
        return t(cx, said::CLOSED);
    }
    error.to_owned().into()
}

/// Whether nobody knows what became of the call: it left the App and no
/// answer came back.
pub(super) fn outcome_unknown(result: &ToolResult) -> bool {
    result.output.to_string().contains("outcome is unknown")
}

/// 「服务 · 工具」 of a call to an MCP server the author added.
pub(super) fn external_tool(call: &ToolCall, cx: &App) -> Option<String> {
    if call.name != "mcp_call" {
        return None;
    }
    let argument = |name: &str| call.arguments[name].as_str().map(str::to_owned);
    let tool = argument("tool")?;
    let server = argument("server").and_then(|id| {
        let mcp = cx.try_global::<crate::mcp::McpGlobal>()?;
        let snapshot = mcp.service.read(cx).manager()?.snapshot();
        let server = snapshot.servers.iter().find(|server| server.id == id)?;
        Some(server.name.clone())
    });
    Some(match server {
        Some(server) => format!("{server} · {tool}"),
        None => tool,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_failure_is_said_in_the_authors_language(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
            let mut state = crate::state::ChatState::new("synthetic").snapshot();
            let mut seen = std::collections::HashSet::new();
            for category in [
                Category::Consent,
                Category::Authentication,
                Category::Balance,
                Category::Quota,
                Category::Network,
                Category::Service,
                Category::Unsupported,
                Category::InvalidResponse,
                Category::Length,
                Category::TooLong,
                Category::Refused,
                Category::Region,
            ] {
                state.model_failure = Some(dr_agent::ModelFailure {
                    category,
                    message: "The provider said so.".into(),
                });
                let said = run_failure(&state, "model provider: The provider said so.", cx);
                assert!(!said.contains("provider"), "{said}");
                assert!(seen.insert(said), "{category:?} reads like another");
            }
            assert!(failure("sqlite: database or disk is full", cx).contains("磁盘满了"));
            let closed = failure(&dr_agent::Error::Closed.to_string(), cx);
            assert!(closed.contains("已经停了"), "{closed}");
            assert_eq!(failure("anything else", cx).as_ref(), "anything else");
        });
    }
}
