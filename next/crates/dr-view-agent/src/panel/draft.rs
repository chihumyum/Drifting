//! A conversation's drafts (「草稿」, [`dr_agent::drafts`]) in the panel: a
//! card where the Agent wrote one, its page, and 「存成条目」.
use super::*;

use dr_agent::drafts::Draft as Text;
use dr_export::{
    Block, ListItem, ListKind,
    import::{ImportFormat, ImportTarget, ParsedDoc, import_docs, markdown_blocks, markdown_runs},
};
use dr_i18n::keys::agent_aside as ka;
use dr_shell::nav::Target;
use dr_ui::components::{Menu, MenuItem, RowIcon, overlay};
use dr_workspace::Actor;

use super::opened::What;

/// How long the page of a new entry is waited for in the book's snapshot.
const NEW_ENTRY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The levels a draft can go into: those whose default template has a text.
fn homes(book: &dr_shell::book::Book) -> Vec<(String, usize)> {
    let Some(v3) = book.v3() else {
        return Vec::new();
    };
    v3.level_tree()
        .into_iter()
        .filter(|(id, _)| {
            v3.levels
                .get(id)
                .and_then(|level| level.settings.default_template.as_deref())
                .and_then(|template| v3.template(template))
                .is_some_and(|template| template.modules.iter().any(|m| m.kind == "prose"))
        })
        .collect()
}

impl AgentPanel {
    /// The drafts of the conversation, oldest first.
    pub fn drafts(&self) -> &[Text] {
        &self.aside.drafts
    }

    /// Opens a draft: in a tab of the right column, or in the narrow panel
    /// in place of the transcript.
    pub fn open_draft(&mut self, id: String, cx: &mut Context<Self>) {
        self.show_list = false;
        if self.docks() {
            let open = self
                .aside
                .opened
                .iter()
                .find(|o| matches!(&o.what, What::Draft(open) if *open == id))
                .map(|o| o.serial);
            match open {
                Some(serial) => self.show_opened(serial, cx),
                None => {
                    self.open_tab(What::Draft(id), cx);
                }
            }
            return;
        }
        self.aside.draft = Some(id);
        self.aside.selection.clear();
        self.aside.save_menu = false;
        cx.notify();
    }

    /// The draft on screen: the one in the tab shown, or in the
    /// transcript's place.
    fn draft_now(&self) -> Option<&Text> {
        let id = match self.opened_now().map(|o| &o.what) {
            Some(What::Draft(id)) => id,
            _ => self.aside.draft.as_ref()?,
        };
        self.aside.drafts.iter().find(|draft| draft.id == *id)
    }

    fn close_draft(&mut self, cx: &mut Context<Self>) {
        self.aside.draft = None;
        self.aside.save_menu = false;
        cx.notify();
    }

    /// The card of the draft a tool call wrote.
    pub(super) fn draft_card(
        &self,
        message: &str,
        output: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = dr_agent::drafts::written(output)?.to_owned();
        let draft = self.aside.drafts.iter().find(|draft| draft.id == id)?;
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let selector = self.sel(&format!("agent-draft-card-{id}"));
        let card = div()
            .id(SharedString::from(format!("agent-draft-card-{message}")))
            .debug_selector(move || selector)
            .role(gpui::Role::Button)
            .aria_label(draft.title.clone())
            .flex()
            .items_center()
            .gap(px(r.card_gap))
            .px(px(r.card_pad_x))
            .py(px(r.card_pad_y))
            .rounded(px(radius::MD))
            .bg(p.paper.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .cursor_pointer()
            .hover(move |st| st.bg(p.wash_hover()))
            .child(sand::icon(sand::Icon::FileText, 15.0, p.ink(3).solid()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(draft.title.clone()),
                    )
                    .child(
                        div()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(t(cx, ka::DRAFT)),
                    ),
            )
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.open_draft(id.clone(), cx);
            }));
        Some(glass::surface(glass::Ground::flat(p.paper), card).into_any_element())
    }

    /// A draft's page; `back` when it stands in the transcript's place (its
    /// tab closes it otherwise).
    pub(super) fn draft_page(
        &mut self,
        id: &str,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self
            .aside
            .drafts
            .iter()
            .find(|draft| draft.id == id)?
            .clone();
        let theme = Theme::of(window, cx);
        let (p, s, r) = (theme.palette, theme.scale, theme.density.rail());
        let homes = self
            .book_view
            .as_ref()
            .map(|book| homes(book))
            .unwrap_or_default();
        let bounds = overlay::use_bounds("agent-draft-save-bounds", window, cx);
        let only = (homes.len() == 1).then(|| homes[0].0.clone());
        let menu = self
            .aside
            .save_menu
            .then(|| self.save_menu(&homes, *bounds.read(cx), window, cx));
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(r.item_gap))
            .px(px(r.pad_x))
            .py(px(r.pad_y))
            .when(back, |el| {
                el.child(
                    PanelIconButton::new("agent-draft-back", sand::Icon::ArrowBack)
                        .label(t(cx, dr_i18n::keys::auth::BACK))
                        .on_click(cx.listener(|panel, _, _, cx| panel.close_draft(cx))),
                )
            })
            .child(
                div()
                    .debug_selector(|| "agent-draft-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .weight(weight::MEDIUM)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(draft.title.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(overlay::probe(bounds))
                    .child(
                        Button::new("agent-draft-save", t(cx, ka::SAVE_AS_ENTRY))
                            .small()
                            .disabled(homes.is_empty() || self.aside.saving)
                            .on_click(cx.listener(move |panel, _, window, cx| match &only {
                                Some(home) => panel.save_draft(home.clone(), window, cx),
                                None => {
                                    panel.aside.save_menu = !panel.aside.save_menu;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        let selection = self.aside.selection.clone();
        let mut pieces = Pieces::new(&selection, format!("draft:{id}"));
        let words = crate::markdown::render_markdown(
            &format!("draft:{id}"),
            &draft.text,
            Some(self.link_opener(cx)),
            Some(&mut pieces),
            window,
            cx,
        );
        Some(
            div()
                .debug_selector(|| "agent-draft-page".into())
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .track_focus(selection.focus_handle())
                .on_action(cx.listener(|panel, _: &dr_shell::actions::Copy, _, cx| {
                    if !panel.aside.selection.copy(cx) {
                        cx.propagate();
                    }
                }))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|panel, _, _, cx| {
                        if panel.aside.selection.selected_text().is_some() {
                            panel.aside.selection.clear();
                            cx.notify();
                        }
                    }),
                )
                .child(head)
                .child(
                    scroll_y(SharedString::from(format!("agent-draft-words-{id}")))
                        .flex_1()
                        .min_h_0()
                        .px(px(r.pad_x))
                        .pb(px(r.pad_y))
                        .child(words),
                )
                .children(menu)
                .into_any_element(),
        )
    }

    fn save_menu(
        &self,
        homes: &[(String, usize)],
        anchor: Option<gpui::Bounds<gpui::Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut menu = Menu::new("agent-draft-homes").exactly(240.0);
        for (id, depth) in homes {
            let Some((book, target)) = self
                .book_view
                .as_ref()
                .zip(Target::from_key(&format!("entry:{id}")))
            else {
                continue;
            };
            let (mark, color) = book.mark(&target);
            let title = SharedString::from(book.title(&target).unwrap_or_default().to_owned());
            let home = id.clone();
            menu = menu.child(
                div().pl(px(*depth as f32 * 16.0)).child(
                    MenuItem::new(
                        SharedString::from(format!("agent-draft-home-{id}")),
                        RowIcon::Mark(mark, color),
                        title,
                    )
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.save_draft(home.clone(), window, cx);
                    })),
                ),
            );
        }
        let place = match anchor {
            Some(rect) => Place::below(rect, 6.0),
            None => Place::Point(window.mouse_position()),
        };
        float(
            place,
            Layer::Popover,
            div()
                .on_mouse_down_out(cx.listener(
                    move |panel, event: &gpui::MouseDownEvent, _, cx| {
                        // The button closes it itself.
                        if anchor.is_none_or(|rect| !rect.contains(&event.position)) {
                            panel.aside.save_menu = false;
                            cx.notify();
                        }
                    },
                ))
                .child(menu),
        )
        .into_any_element()
    }

    /// Makes the open draft an entry under the level `home`, and opens it.
    fn save_draft(&mut self, home: String, window: &mut Window, cx: &mut Context<Self>) {
        self.aside.save_menu = false;
        let (Some(controller), Some(book), Some(draft)) = (
            self.controller.clone(),
            self.book.clone(),
            self.draft_now().cloned(),
        ) else {
            return;
        };
        if self.aside.saving || dr_shell::release::is_releasing(cx) {
            return;
        }
        self.aside.saving = true;
        self.error = None;
        let owner = book.clone();
        let made = cx.background_executor().spawn(async move {
            let doc = ParsedDoc {
                title: draft.title.clone(),
                blocks: draft_blocks(&draft.text),
                format: ImportFormat::Markdown,
                filename: String::new(),
                warnings: Vec::new(),
            };
            controller.with_workspace(|ws| {
                import_docs(
                    ws,
                    &Actor::User,
                    owner.as_str(),
                    &ImportTarget::new(home),
                    &[(draft.title, doc)],
                    None,
                )
                .map_err(|error| error.to_string())?
                .pop()
                .ok_or_else(|| "nothing was made".to_owned())?
                .result
                .map(|made| made.id)
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            let target = made
                .as_ref()
                .ok()
                .and_then(|id| Target::from_key(&format!("entry:{id}")));
            if let Some(target) = &target {
                // The window's book reads the new entry a moment later.
                let until = std::time::Instant::now() + NEW_ENTRY_WAIT;
                while std::time::Instant::now() < until {
                    let here = this
                        .update(cx, |panel, _| {
                            panel.book.as_ref() != Some(&book)
                                || panel
                                    .book_view
                                    .as_ref()
                                    .is_some_and(|book| book.exists(target))
                        })
                        .unwrap_or(true);
                    if here {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(30))
                        .await;
                }
            }
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.aside.saving = false;
                match target {
                    Some(target) if panel.book.as_ref() == Some(&book) => {
                        panel.open_page(&target, None, window, cx);
                    }
                    Some(_) => {}
                    None => {
                        if let Err(error) = &made {
                            log::warn!("a draft was not stored: {error}");
                        }
                        panel.error = Some(t(cx, ka::SAVE_FAILED).to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// A draft's Markdown as manuscript blocks. What reads a `.md` file makes
/// its list items plain paragraphs (0.1's rule); a draft keeps its lists.
fn draft_blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut other = String::new();
    let mut fenced = false;
    // Whether the last line belongs to a list item.
    let mut in_item = false;
    let flush = |other: &mut String, out: &mut Vec<Block>| {
        if !other.trim().is_empty() {
            out.extend(markdown_blocks(other));
        }
        other.clear();
    };
    for line in text.lines() {
        let words = line.trim_start();
        if words.starts_with("```") || words.starts_with("~~~") {
            fenced = !fenced;
        }
        let item = (!fenced).then(|| list_item(line)).flatten();
        if let Some((kind, item)) = item {
            flush(&mut other, &mut out);
            match out.last_mut() {
                Some(Block::List { kind: last, items }) if *last == kind => items.push(item),
                _ => out.push(Block::List {
                    kind,
                    items: vec![item],
                }),
            }
            in_item = true;
        } else if in_item && words.is_empty() {
            // Items may stand apart.
        } else if in_item && line.starts_with([' ', '\t']) && !fenced {
            // The item goes on in the next line.
            if let Some(Block::List { items, .. }) = out.last_mut()
                && let Some(item) = items.last_mut()
            {
                item.runs.extend(markdown_runs(&format!("\n{words}")));
            }
        } else {
            in_item = false;
            other.push_str(line);
            other.push('\n');
        }
    }
    flush(&mut other, &mut out);
    out
}

/// `- `, `1. ` or `- [ ] ` and what follows, by how far it is indented.
fn list_item(line: &str) -> Option<(ListKind, ListItem)> {
    let words = line.trim_start();
    let indent: usize = line[..line.len() - words.len()]
        .chars()
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    // `---`, `* * *`: a break.
    let marks = words.chars().filter(|c| !c.is_whitespace());
    if marks.clone().count() >= 3
        && (marks.clone().all(|c| c == '-') || marks.clone().all(|c| c == '*'))
    {
        return None;
    }
    let digits = words.chars().take_while(char::is_ascii_digit).count();
    let (kind, rest) = if let Some(rest) = words.strip_prefix(['-', '*', '+']) {
        (ListKind::Bullet, rest)
    } else if (1..=9).contains(&digits) {
        (ListKind::Ordered, words[digits..].strip_prefix(['.', ')'])?)
    } else {
        return None;
    };
    let rest = rest.strip_prefix([' ', '\t'])?.trim();
    let task = [("[ ] ", false), ("[x] ", true), ("[X] ", true)]
        .into_iter()
        .find_map(|(mark, checked)| Some((rest.strip_prefix(mark)?, checked)));
    let (kind, rest, checked) = match task {
        Some((rest, checked)) => (ListKind::Task, rest, checked),
        None => (kind, rest, false),
    };
    Some((
        kind,
        ListItem {
            runs: markdown_runs(rest),
            level: u8::try_from(indent / 2).unwrap_or(u8::MAX).min(8),
            checked,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drafts_lists_stay_lists() {
        let text = "# 题\n\n先说\n\n- 甲\n  - 乙 **重**\n    接着\n\n- 丙\n1. 一\n- [x] 做完\n\n---\n\n```\n- 不是\n```\n";
        let blocks = draft_blocks(text);
        let shape: Vec<String> = blocks
            .iter()
            .map(|block| match block {
                Block::List { kind, items } => format!(
                    "{kind:?} {}",
                    items
                        .iter()
                        .map(|item| {
                            let words: String = item.runs.iter().map(|r| r.text.as_str()).collect();
                            format!("{}{}{words:?}", item.level, item.checked)
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                Block::Heading { .. } => "heading".into(),
                Block::Paragraph { .. } => "paragraph".into(),
                Block::Break => "break".into(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "heading",
                "paragraph",
                "Bullet 0false\"甲\" 1false\"乙 重 接着\" 0false\"丙\"",
                "Ordered 0false\"一\"",
                "Task 0true\"做完\"",
                "break",
                // The reader's rule for code (0.1's); its lines are no items.
                "paragraph",
            ]
        );
    }
}
