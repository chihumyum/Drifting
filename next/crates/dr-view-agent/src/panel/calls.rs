//! A tool call's line in the conversation: its name and what it is about.
use super::*;

use dr_agent::ToolCall;

impl AgentPanel {
    /// A call's name and what it is about: an object by its title, and
    /// nothing where all that is known is its id.
    pub(super) fn call_line(&self, call: &ToolCall) -> (String, Option<String>) {
        let about = subject(call).and_then(|about| match about {
            Subject::Words(words) => Some(words.to_owned()),
            Subject::Object(object) => {
                let id = object.split_once(':').map_or(object, |(_, id)| id);
                let id = id.split(['/', '#']).next().unwrap_or(id);
                if !is_id(id) {
                    return Some(object.to_owned());
                }
                let book = self.book_view.as_ref()?;
                let trashed = || Some(book.v3()?.trashed_titles.get(id)?.trim().to_owned());
                ["entry", "template", "book-view", "material"]
                    .iter()
                    .filter_map(|kind| {
                        let target = dr_shell::nav::Target::from_key(&format!("{kind}:{id}"))?;
                        Some(book.title(&target)?.trim().to_owned())
                    })
                    .find(|title| !title.is_empty())
                    .or_else(trashed)
            }
        });
        let name = data::tool_name(call).to_owned();
        (name, about.map(|words| head::cut(&words, 36).to_string()))
    }
}

/// Whether the entry at `at` ends in calls and the next words after it (their
/// results aside) are calls again.
pub(super) fn go_on(messages: &[ChatMessage], at: usize) -> bool {
    let blocks = |m: &ChatMessage| match &m.content {
        MessageContent::Assistant { message } => {
            let call = |b: Option<&ContentBlock>| matches!(b, Some(ContentBlock::ToolCall { .. }));
            Some((call(message.blocks.first()), call(message.blocks.last())))
        }
        _ => None,
    };
    messages[at..].first().and_then(blocks).is_some_and(|b| b.1)
        && messages[at + 1..]
            .iter()
            .find(|m| !matches!(m.content, MessageContent::ToolResult { .. }))
            .and_then(blocks)
            .is_some_and(|b| b.0)
}

/// Whether `value` is an object's id, which says nothing to a reader.
fn is_id(value: &str) -> bool {
    value.len() == 36
        && value.char_indices().all(|(at, c)| match at {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// What a call is about, of its arguments: the words of the first that has
/// any, or the object it names.
#[derive(Debug, PartialEq)]
enum Subject<'a> {
    Words(&'a str),
    Object(&'a str),
}

fn subject(call: &ToolCall) -> Option<Subject<'_>> {
    let args = if call.name == "call_tool" {
        call.arguments.get("arguments").unwrap_or(&call.arguments)
    } else {
        &call.arguments
    };
    fn text(value: Option<&serde_json::Value>) -> Option<&str> {
        value
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    ["title", "name", "query", "find", "prompt", "objective"]
        .iter()
        .find_map(|key| text(args.get(*key)))
        .map(Subject::Words)
        .or_else(|| {
            ["doc", "id", "entry"]
                .iter()
                .find_map(|key| text(args.get(*key)))
                .or_else(|| text(args.get("target").and_then(|t| t.get("id"))))
                .map(Subject::Object)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "019a3f62-5bd0-73f5-9959-945a5431b1a4";

    fn call(name: &str, arguments: serde_json::Value) -> ToolCall {
        ToolCall {
            id: "a".into(),
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn a_line_says_the_words_of_a_call_or_the_object_it_names() {
        let of = |arguments| {
            let call = call("call_tool", json!({"name": "x", "arguments": arguments}));
            subject(&call).map(|about| match about {
                Subject::Words(words) => ("words", words.to_owned()),
                Subject::Object(id) => ("object", id.to_owned()),
            })
        };
        let words = |s: &str| Some(("words", s.to_owned()));
        let object = |s: &str| Some(("object", s.to_owned()));
        assert_eq!(of(json!({"id": ID, "title": " 开场 "})), words("开场"));
        assert_eq!(of(json!({"id": ID, "title": ""})), object(ID));
        assert_eq!(of(json!({"doc": "body:x/y"})), object("body:x/y"));
        assert_eq!(
            of(json!({"target": {"kind": "entry", "id": ID}})),
            object(ID)
        );
        assert_eq!(of(json!({"limit": 3})), None);
        let own = call("write_draft", json!({"title": "另一种开头"}));
        assert_eq!(subject(&own), Some(Subject::Words("另一种开头")));
        assert!(is_id(ID));
        assert!(!is_id("第一章") && !is_id(&ID[1..]) && !is_id(&"-".repeat(36)));
    }

    #[test]
    fn rounds_of_calls_are_one_list_until_words_come() {
        let message = |content| ChatMessage {
            id: "m".into(),
            session: "s".into(),
            turn: 1,
            content,
        };
        let says = |blocks| {
            message(MessageContent::Assistant {
                message: AssistantMessage {
                    blocks,
                    ..AssistantMessage::default()
                },
            })
        };
        let calls = || {
            says(vec![ContentBlock::ToolCall {
                call: call("prose.read", json!({})),
            }])
        };
        let words = || {
            says(vec![ContentBlock::Text {
                index: 0,
                text: "好".into(),
            }])
        };
        let result = || {
            message(MessageContent::ToolResult {
                call: "a".into(),
                status: dr_agent::ToolStatus::Success,
                output: json!(null),
            })
        };
        let list = [calls(), result(), calls(), result(), words(), calls()];
        let on: Vec<bool> = (0..list.len()).map(|at| go_on(&list, at)).collect();
        assert_eq!(on, [true, false, false, false, false, false]);
    }
}
