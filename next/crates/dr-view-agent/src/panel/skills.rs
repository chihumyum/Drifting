//! Skills in the Agent panel (`docs/rust-rewrite/skills.md` §4):
//!
//! - the composer's `/` list: the panel's own command (a side chat,
//!   [`side_words`]), then the Skills on in this book, filtered by what is
//!   typed after the `/`; a Skill picked is a 「/名字」 link, and every one
//!   still in the words when they are sent names that Skill
//!   (`Start.skills`);
//! - the author's message draws each Skill it named as the same link;
//! - a `read_skill` call is one line, 「read_skill · 名字」, which opens on
//!   what was read; its result has no line of its own.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dr_agent::{NamedSkill, skills::READ_TOOL};
use dr_model::id::{BookId, SkillId};
use dr_ui::linked::{AtItem, Candidates, Draft, Link};
use dr_workspace::{
    Actor, Workspace,
    commands::v3::skill::{ListIn, SkillList, SkillSummary, is_skill_store_event},
};
use gpui::{AppContext as _, Context, SharedString};
use serde_json::Value;

use super::AgentPanel;
use crate::state::{ChatMessage, MessageContent};

/// The Skills on in the panel's book, as last read: what `/` offers.
#[derive(Clone, Default)]
pub(super) struct OnSkills(Rc<RefCell<Vec<SkillSummary>>>);

impl OnSkills {
    /// The composer's `/` list, reading these.
    pub(super) fn candidates(&self) -> Candidates {
        let skills = self.0.clone();
        Rc::new(move |query, _| slash_items(&skills.borrow(), query))
    }
}

/// The names of the command that begins a side chat.
const SIDE_COMMANDS: [&str; 2] = ["btw", "side chat"];

/// Whether the conversation shown can have a side chat: the panel says so
/// at each drawing, the composer's list reads it.
#[derive(Clone, Default)]
pub(super) struct SideOffer(pub Rc<Cell<bool>>);

impl SideOffer {
    /// The composer's commands: 「/btw」, while it can be used.
    pub(super) fn commands(&self) -> Candidates {
        let offered = self.0.clone();
        Rc::new(move |query, cx| {
            let typed = query.trim_start().to_lowercase();
            let named = side_words(query).is_some()
                || SIDE_COMMANDS.iter().any(|name| name.starts_with(&typed));
            if !offered.get() || !named {
                return Vec::new();
            }
            vec![AtItem {
                target: "side".into(),
                label: "btw".into(),
                detail: Some("side chat".into()),
                description: Some(dr_shell::strings::t(
                    cx,
                    dr_i18n::keys::agent_aside::NEW_SIDE,
                )),
                mark: None,
            }]
        })
    }
}

/// What is asked in 「btw 问题」 or 「side chat 问题」 (without the `/`), empty
/// for the command alone; `None` for any other words.
pub(super) fn side_words(words: &str) -> Option<&str> {
    SIDE_COMMANDS.iter().find_map(|name| {
        let head = words.get(..name.len())?;
        let rest = &words[name.len()..];
        (head.eq_ignore_ascii_case(name) && rest.chars().next().is_none_or(char::is_whitespace))
            .then(|| rest.trim())
    })
}

/// What the `/` list offers after `/query`: the Skills whose name holds
/// the words typed (case aside), in the list's order (the newest first),
/// each with its description on one line.
pub fn slash_items(skills: &[SkillSummary], query: &str) -> Vec<AtItem> {
    let query = query.trim_start().to_lowercase();
    skills
        .iter()
        .filter(|s| s.name.to_lowercase().contains(&query))
        .map(|s| AtItem {
            target: s.id.clone().into(),
            label: s.name.clone().into(),
            detail: None,
            description: Some(
                s.description
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .into(),
            ),
            mark: None,
        })
        .collect()
}

/// The Skills the composer's words still name: each 「/名字」 link, once,
/// in order.
pub fn named_skills(draft: &Draft) -> Vec<NamedSkill> {
    let mut named: Vec<NamedSkill> = Vec::new();
    for link in &draft.links {
        let Ok(id) = SkillId::parse(&link.target) else {
            continue;
        };
        let words = &draft.text[link.range.clone()];
        let name = words.strip_prefix('/').unwrap_or(words).to_owned();
        if !named.iter().any(|n| n.id == id) {
            named.push(NamedSkill { id, name });
        }
    }
    named
}

/// `text` with each Skill it names as a link: 「/名字」 where it starts the
/// text or follows whitespace, as the composer drew it.
pub fn message_draft(text: &str, skills: &[NamedSkill]) -> Draft {
    let mut links = Vec::new();
    for skill in skills {
        let token = format!("/{}", skill.name);
        for (at, _) in text.match_indices(&token) {
            if text[..at]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
            {
                links.push(Link {
                    range: at..at + token.len(),
                    target: SharedString::from(skill.id.to_string()),
                });
            }
        }
    }
    Draft::new(text, links)
}

/// What a `read_skill` result shows when its line is opened: the Skill's
/// instructions, the attached file's text, the Skills listed, or what
/// went wrong.
pub fn read_text(output: &Value) -> String {
    if let Some(text) = output["instructions"]
        .as_str()
        .or_else(|| output["text"].as_str())
    {
        return text.to_owned();
    }
    if let Some(list) = output["skills"].as_array() {
        return list
            .iter()
            .map(|s| {
                format!(
                    "{}: {}",
                    s["name"].as_str().unwrap_or_default(),
                    s["description"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    output["error"]["message"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| crate::data::result_text(output))
}

/// 「read_skill · 名字」, and the file when one was read.
pub fn read_label(arguments: &Value) -> String {
    let mut label = READ_TOOL.to_owned();
    for part in [&arguments["name"], &arguments["file"]] {
        if let Some(part) = part.as_str().map(str::trim).filter(|p| !p.is_empty()) {
            label.push_str(" · ");
            label.push_str(part);
        }
    }
    label
}

impl AgentPanel {
    /// Reads the Skills on in `book` again whenever they or the book's
    /// switches change.
    pub(super) fn listen_skills(&mut self, lib: &Workspace, cx: &mut Context<Self>) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        self.skill_store = Some(lib.library().subscribe(move |event| {
            let book =
                matches!(event, dr_store::StoreEvent::Doc(ev) if ev.doc_id.starts_with("book:"));
            if book || is_skill_store_event(event) {
                let _ = tx.unbounded_send(());
            }
        }));
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |panel, cx| panel.read_skills(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        self.read_skills(cx);
    }

    /// The Skills on in the panel's book, for `/`.
    pub(super) fn read_skills(&mut self, cx: &mut Context<Self>) {
        let (Some(lib), Some(book)) = (self.library(cx), self.book.clone()) else {
            self.on_skills.0.borrow_mut().clear();
            return;
        };
        let job = cx.background_spawn(async move { skills_on(&lib, &book) });
        let skills = self.on_skills.clone();
        cx.spawn(async move |this, cx| {
            let on = job.await;
            this.update(cx, |panel, _| {
                // Only for the book still followed.
                if let Some((book, on)) = on
                    && panel.book.as_ref() == Some(&book)
                {
                    *skills.0.borrow_mut() = on;
                }
            })
            .ok();
        })
        .detach();
    }

    /// The author's words, each Skill they named a 「/名字」 link as in
    /// the composer; selectable as the message's piece (2026-12-17).
    pub(super) fn user_words(
        &self,
        message: &ChatMessage,
        pieces: &mut crate::markdown::Pieces,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> gpui::AnyElement {
        use gpui::{InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _};
        let MessageContent::User { text, skills, .. } = &message.content else {
            return gpui::Empty.into_any_element();
        };
        let id = SharedString::from(format!("agent-message-words-{}", message.id));
        let mut words = dr_ui::selectable::selectable(id, text.clone());
        if skills.is_empty() {
            return pieces.place(words, dr_ui::selectable::Joint::Block);
        }
        // The links in reading order, none over another.
        let mut links: Vec<_> = message_draft(text, skills)
            .links
            .into_iter()
            .map(|l| l.range)
            .collect();
        links.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut end = 0;
        links.retain(|r| {
            let keep = r.start >= end;
            end = end.max(r.end);
            keep
        });
        let accent = dr_ui::Theme::of(window, cx).palette.accent.solid();
        words = words.highlights(links.iter().map(|r| {
            (
                r.clone(),
                gpui::HighlightStyle {
                    color: Some(accent),
                    ..Default::default()
                },
            )
        }));
        for range in links {
            words = words.stroke(range);
        }
        let selector = format!("agent-message-skills-{}", message.id);
        gpui::div()
            .min_w_0()
            .debug_selector(move || selector)
            .child(pieces.place(words, dr_ui::selectable::Joint::Block))
            .into_any_element()
    }

    fn library(&self, cx: &gpui::App) -> Option<Workspace> {
        cx.try_global::<dr_shell::Services>()
            .and_then(|s| s.library.clone())
    }

    /// Whether `call` is in the conversation shown (what came of it then
    /// stands on its line).
    pub(super) fn has_call(&self, call: &str) -> bool {
        self.snapshot.iter().flat_map(|s| &s.messages).any(|m| {
            matches!(&m.content, MessageContent::Assistant { message } if message.blocks.iter().any(|b| {
                matches!(b, dr_agent::ContentBlock::ToolCall { call: c } if c.id == call)
            }))
        })
    }

    /// What came of `call`, once anything has.
    pub(super) fn tool_result(&self, call: &str) -> Option<(&dr_agent::ToolStatus, &Value)> {
        self.snapshot
            .iter()
            .flat_map(|s| &s.messages)
            .find_map(|m| match &m.content {
                MessageContent::ToolResult {
                    call: c,
                    status,
                    output,
                } if c == call => Some((status, output)),
                _ => None,
            })
    }
}

/// The Skills on in `book`, with the book they are of.
fn skills_on(lib: &Workspace, book: &BookId) -> Option<(BookId, Vec<SkillSummary>)> {
    let list = lib
        .run::<SkillList>(
            &Actor::User,
            ListIn {
                book: Some(book.to_string()),
            },
        )
        .map_err(|error| log::warn!("the Skills could not be read: {error}"))
        .ok()?
        .output;
    Some((
        book.clone(),
        list.into_iter().filter(|s| s.on != Some(false)).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(id: &SkillId, name: &str, description: &str) -> SkillSummary {
        SkillSummary {
            id: id.to_string(),
            name: name.into(),
            description: description.into(),
            files: Vec::new(),
            left_out: Vec::new(),
            created_at: 1,
            updated_at: 1,
            on: Some(true),
        }
    }

    #[test]
    fn typing_after_the_slash_filters_by_name() {
        let (a, b) = (SkillId::new_v7(), SkillId::new_v7());
        let skills = [
            skill(&a, "去 AI 味", "改稿时删掉套话、\n对仗排比。"),
            skill(&b, "Dialogue Pace", "检查对话。"),
        ];
        let names = |q| -> Vec<String> {
            slash_items(&skills, q)
                .into_iter()
                .map(|i| i.label.to_string())
                .collect()
        };
        assert_eq!(names(""), ["去 AI 味", "Dialogue Pace"]);
        assert_eq!(names("去 ai"), ["去 AI 味"]);
        assert_eq!(names("pace"), ["Dialogue Pace"]);
        assert!(names("打斗").is_empty());
        let first = &slash_items(&skills, "")[0];
        assert_eq!(first.target.as_ref(), a.to_string());
        assert_eq!(
            first.description.as_deref(),
            Some("改稿时删掉套话、 对仗排比。")
        );
    }

    #[test]
    fn a_side_chat_is_asked_for_by_either_name() {
        assert_eq!(side_words("btw"), Some(""));
        assert_eq!(side_words("BTW 他几岁？"), Some("他几岁？"));
        assert_eq!(side_words("side chat\n他几岁？"), Some("他几岁？"));
        assert_eq!(side_words("btwx"), None);
        assert_eq!(side_words("bt"), None);
        assert_eq!(side_words("去 AI 味"), None);
    }

    #[test]
    fn the_links_left_in_the_words_name_the_skills_once_each() {
        let (a, b) = (SkillId::new_v7(), SkillId::new_v7());
        let text = "/去 AI 味 和 /对话节奏 再 /去 AI 味";
        let at = |token: &str, from: usize| {
            let start = from + text[from..].find(token).unwrap();
            start..start + token.len()
        };
        let (first, second) = (at("/去 AI 味", 0), at("/对话节奏", 0));
        let third = at("/去 AI 味", second.end);
        let draft = Draft::new(
            text,
            vec![
                Link {
                    range: first,
                    target: a.to_string().into(),
                },
                Link {
                    range: second,
                    target: b.to_string().into(),
                },
                Link {
                    range: third,
                    target: a.to_string().into(),
                },
            ],
        );
        let named = named_skills(&draft);
        assert_eq!(
            named,
            [
                NamedSkill {
                    id: a.clone(),
                    name: "去 AI 味".into()
                },
                NamedSkill {
                    id: b,
                    name: "对话节奏".into()
                }
            ]
        );
        // A link edited inside is no longer one: it names nothing.
        let mut cut = draft.clone();
        cut.changed(&text.replacen("对话", "对", 1));
        assert_eq!(named_skills(&cut), named[..1]);
        // The author's message draws each named Skill as a link again, not
        // inside a word.
        let shown = message_draft("/去 AI 味 看一下 a/去 AI 味", &named[..1]);
        assert_eq!(shown.links.len(), 1);
        assert_eq!(&shown.text[shown.links[0].range.clone()], "/去 AI 味");
    }

    #[test]
    fn a_read_skill_line_opens_on_what_was_read() {
        let args = serde_json::json!({"name": "去 AI 味"});
        assert_eq!(read_label(&args), "read_skill · 去 AI 味");
        let file = serde_json::json!({"name": "去 AI 味", "file": "refs/套话.md"});
        assert_eq!(read_label(&file), "read_skill · 去 AI 味 · refs/套话.md");
        assert_eq!(
            read_text(&serde_json::json!({"name": "x", "instructions": "# 去 AI 味\n"})),
            "# 去 AI 味\n"
        );
        assert_eq!(
            read_text(&serde_json::json!({"name": "x", "file": "f", "text": "- 综上所述\n"})),
            "- 综上所述\n"
        );
        assert_eq!(
            read_text(
                &serde_json::json!({"error": {"code": "not_found", "message": "no such skill"}})
            ),
            "no such skill"
        );
    }
}
