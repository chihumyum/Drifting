//! The row of templates under a new entry's title (r1204, the author's
//! prototype 甲, 「先建后选」): an entry the 「新建」 page just made
//! ([`dr_shell::v3::fresh`]) opens with 「选择模板」 and every template it
//! can switch to under its title, its own lit. A press on another switches
//! the entry to it, the same write as the hover card's 「换模板」
//! (`entry.update` with `template`, held to the page's snapshot, with
//! 「撤销」 in the notice); a press on any folds the row away, and so does
//! writing in any of the entry's modules (the recommended 甲: a body typed
//! in, a field, a table or a picture changed). Templates without 「层级」
//! first, then those with it, each in the book's order.
//!
//! An entry nothing said a place for (made while the left column was on
//! 「全部」, the outermost not chosen) goes in the same step to where the
//! template's entries usually live (`dr_model::v3::usual_home`): a 「章」
//! picked on the 「新建」 page lives in 「书稿」, not beside it (X-saf2-7).
use std::collections::BTreeMap;

use dr_i18n::keys;
use dr_shell::{
    book::Book,
    nav::Target,
    pages::PageViewHost,
    strings::t,
    v3::{EntryHost, Rendered, fresh::FreshEntries},
};
use dr_ui::{
    Theme,
    fonts::Role,
    glass::{self, Kind as GlassKind, Mode, Spec, Tone},
    sand::KindMark,
    style::DrStyled,
    tokens::radius,
};
use dr_workspace::{WsError, commands::v3::types};
use gpui::{prelude::*, *};
use serde_json::json;

use crate::data::v3::{prepare, switch_templates, usual_home};

pub fn register(cx: &mut App) {
    dr_shell::v3::add_entry_head_part(cx, |host, _, cx| {
        if !dr_shell::v3::fresh::is_fresh(&host.entry, cx) {
            return None;
        }
        let view = cx.new(|cx| TemplateRow::new(host, cx));
        let weak = view.downgrade();
        Some(Rendered::new(view).on_refresh(move |book, cx| {
            let _ = weak.update(cx, |row, cx| row.refresh(book, cx));
        }))
    });
}

/// The row's debug selector (tests); a template's chip is
/// `v5-template-row-<template id>`.
pub const ROW: &str = "v5-template-row";

/// What an entry holds in its modules, as the book shows it: a change in
/// it is the author writing there (bodies are told by their typing, F4's
/// `WritingTyped`, and by their words).
#[derive(Clone, PartialEq)]
struct Written {
    fields: BTreeMap<String, BTreeMap<String, types::FieldValue>>,
    kv: BTreeMap<String, Vec<types::KvEntry>>,
    media: BTreeMap<String, Vec<types::MediaItem>>,
    arrangements: BTreeMap<String, String>,
    words: u64,
}

impl Written {
    fn of(book: &Book, entry: &str) -> Option<Written> {
        let v = book.v3()?;
        let e = v.entry(entry)?;
        Some(Written {
            fields: e.fields.clone(),
            kv: e.kv.clone(),
            media: e.media.clone(),
            arrangements: e.arrangements.clone(),
            words: v.entry_words(entry),
        })
    }
}

pub struct TemplateRow {
    host: EntryHost,
    /// What the entry held when its page opened.
    made: Option<Written>,
    _fresh: Subscription,
}

impl TemplateRow {
    fn new(host: EntryHost, cx: &mut Context<Self>) -> Self {
        let made = Written::of(&host.page.book, &host.entry);
        TemplateRow {
            host,
            made,
            _fresh: cx.observe_global::<FreshEntries>(|_, cx| cx.notify()),
        }
    }

    fn refresh(&mut self, book: std::rc::Rc<Book>, cx: &mut Context<Self>) {
        self.host.page.book = book;
        let now = Written::of(&self.host.page.book, &self.host.entry);
        match (&self.made, &now) {
            (Some(made), Some(now)) if made != now => {
                dr_shell::v3::fresh::settle(&self.host.entry, cx);
            }
            // Opened on a snapshot before the entry: what it holds now is
            // what it was made with.
            (None, Some(_)) => self.made = now,
            _ => {}
        }
        cx.notify();
    }

    /// A press on `template`'s chip: the row folds away; another template
    /// than the entry's own switches it.
    pub fn pick(&mut self, template: &str, cx: &mut Context<Self>) {
        let unplaced = dr_shell::v3::fresh::is_unplaced(&self.host.entry, cx);
        dr_shell::v3::fresh::settle(&self.host.entry, cx);
        let host = self.host.page.clone();
        let entry = self.host.entry.clone();
        let current = host
            .book
            .v3()
            .and_then(|v| v.entry(&entry))
            .and_then(|e| e.template.clone());
        if current.as_deref() == Some(template)
            || !switch_templates(&host.book, &entry)
                .iter()
                .any(|id| id == template)
        {
            return;
        }
        let home = unplaced
            .then(|| usual_home(&host.book, &entry, template))
            .flatten();
        change_template(host, entry, template.to_owned(), home, cx);
    }
}

/// The hover card's 「换模板」 write (`dialogs::v3::EntryPicker`): held to
/// the snapshot shown, off the main thread, 「撤销」 offered once done; a
/// refusal says so in a notice.
fn change_template(
    host: PageViewHost,
    entry: String,
    template: String,
    home: Option<String>,
    cx: &mut App,
) {
    let mut input = json!({ "book": host.book_id, "id": entry, "template": template });
    if let Some(home) = &home {
        input["settle"] = json!(home);
    }
    let edit = match prepare(&host.book, "entry.update", input) {
        Ok(edit) => edit,
        Err(error) => {
            log::warn!("template row: {error}");
            return;
        }
    };
    let lib = host.library.clone();
    let job = cx.background_spawn(async move { edit.commit_answer(&lib) });
    cx.spawn(async move |cx| {
        let answer: Result<serde_json::Value, WsError> = job.await;
        cx.update(|cx| match answer {
            Ok(answer) => {
                if home.is_some() {
                    crate::create_page::show_home(&host, home.as_deref(), cx);
                }
                let label = t(cx, keys::v3_shell::CHANGE_TEMPLATE);
                dr_shell::workspace::toast::offer_undo_after(&host, label, &entry, &answer, cx);
            }
            Err(error) => {
                log::warn!("template row: {error}");
                let text = t(cx, keys::common::SAVE_FAILED);
                let book = host.book_id.clone();
                let _ = host.workspace.update(cx, |ws, cx| {
                    if ws.book_id == book {
                        ws.toast_error(text, cx);
                    }
                });
            }
        });
    })
    .detach();
}

impl Render for TemplateRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !dr_shell::v3::fresh::is_fresh(&self.host.entry, cx) {
            return div().into_any_element();
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let book = self.host.page.book.clone();
        let Some(v) = book.v3() else {
            return div().into_any_element();
        };
        let current = v.entry(&self.host.entry).and_then(|e| e.template.clone());
        let choices = switch_templates(&book, &self.host.entry);
        let (plain, levels): (Vec<_>, Vec<_>) = choices
            .iter()
            .filter_map(|id| v.template(id))
            .partition(|template| !template.level);
        let mut rows = div().flex().flex_col().gap(px(8.0));
        for group in [plain, levels] {
            if group.is_empty() {
                continue;
            }
            let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
            for template in group {
                let id = template.id.clone();
                let on = current.as_deref() == Some(id.as_str());
                let (mark, color) = id
                    .parse()
                    .map(|tid| book.mark(&Target::Template(tid)))
                    .unwrap_or((dr_ui::sand::Kind::Element, None));
                let chip_id = SharedString::from(format!("{ROW}-{id}"));
                let selector = chip_id.clone();
                let name = SharedString::from(template.name.clone());
                let pick = id.clone();
                row = row.child(
                    glass::glass_box(
                        chip_id.clone(),
                        GlassKind::Rest,
                        Mode::default(),
                        on,
                        Spec::new(Tone::Clear, radius::SM),
                        window,
                        cx,
                    )
                    .debug_selector(move || selector.to_string())
                    .role(gpui::Role::Button)
                    .aria_label(name.clone())
                    .h(px(s.control_height))
                    .pl(px(9.0))
                    .pr(px(11.0))
                    .rounded(px(radius::SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.control_height)
                    .text_color((if on { p.ink(1) } else { p.ink(2) }).solid())
                    .child(
                        KindMark::new(SharedString::from(format!("{chip_id}-mark")), mark)
                            .scale(0.8)
                            .when_some(color, |m, c| m.color(c)),
                    )
                    .child(name)
                    // A new entry's title waits for its name: it keeps the
                    // keyboard while the template is chosen.
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|row, _, window, cx| {
                            let head = dr_view_page::entry_head::head_of(&row.host.entry, cx);
                            if head.is_some_and(|head| {
                                let title = head.read(cx).title().focus_handle(cx);
                                title.is_focused(window)
                            }) {
                                window.prevent_default();
                            }
                        }),
                    )
                    .on_click(cx.listener(move |row, _, _, cx| row.pick(&pick, cx))),
                );
            }
            rows = rows.child(row);
        }
        div()
            .id(ROW)
            .debug_selector(|| ROW.to_string())
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .font_role(Role::Index)
                    .type_px(s.secondary, s.line_caption + 2.0)
                    .text_color(p.ink(4).solid())
                    .child(t(cx, keys::template_editor::CHOOSE_TEMPLATE)),
            )
            .child(rows)
            .into_any_element()
    }
}
