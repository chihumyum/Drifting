//! The shared entry card. Operation pickers are supplied by G2; callers may
//! add their own rows without replacing the common header or danger boundary.
use crate::{
    nav::{Open, Target},
    pages::{CardRows, PageMenuHost, PageMenuItem, RunRow},
    strings::{t, tf},
};
use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::{CardAction, CardBody, CardKeys, menu::RowIcon},
    fonts::Role,
    sand::{self, Icon},
    style::DrStyled as _,
    tokens::menu as menu_tok,
};
use dr_workspace::commands::v3::types::FieldValue;
use gpui::{prelude::*, *};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryAction {
    /// A new entry living under the entry (or beside it, when nothing can
    /// live under it).
    New,
    ChangeTemplate,
    BelongTo,
    /// A new entry attached to the entry (`entry.create` with `host`): the
    /// 「新建」 of an entry page's 「挂在这里的条目」 (`kernel-v5.md` §16
    /// 「新建」). Not on the card.
    NewAttached,
}

pub struct Row {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: RowIcon,
    pub danger: bool,
    pub checked: bool,
    /// None means the owning group has no handler for this entry yet.
    pub run: Option<RunRow>,
    /// A switch that goes nowhere (「层级」): run from the keyboard, the
    /// card stays open with the keyboard on it, its tick turned at once
    /// (KB, `kernel-v5.md` §15 item 48). Every other row closes the card.
    pub stays_open: bool,
}
/// The rows that are switches the card stays open for (KB): only 「层级」
/// (`dr-view-elements`' `entry-toggle-level`).
pub const STAYS_OPEN: &[&str] = &["entry-toggle-level"];
/// The row that puts the entry into Recently Deleted.
pub const TRASH: &str = "entry-trash";
/// The row that opens the entry (not on its own page's ⋯ menu).
pub const OPEN: &str = "entry-open";
impl From<PageMenuItem> for Row {
    fn from(row: PageMenuItem) -> Self {
        let stays_open = STAYS_OPEN.contains(&row.id.as_ref());
        Self {
            id: row.id,
            label: row.label,
            icon: row.icon,
            danger: row.danger,
            checked: row.checked,
            run: Some(row.run),
            stays_open,
        }
    }
}
fn open(host: &PageMenuHost, target: Target) -> RunRow {
    let weak = host.workspace.clone();
    let book = host.book_id.clone();
    Rc::new(move |_, cx| {
        if let Some(ws) = weak.upgrade() {
            ws.update(cx, |ws, cx| {
                if ws.book_id == book && ws.book.exists(&target) {
                    ws.open(target.clone(), Open::KEEP, cx);
                }
            });
        }
    })
}
/// Common rows, with the registered and per-surface extensions. Danger rows
/// always come last; the author sees each common action exactly once.
pub fn rows(target: &Target, host: &PageMenuHost, extra: &CardRows, cx: &App) -> Vec<Row> {
    let Target::Entry { id, .. } = target else {
        return Vec::new();
    };
    let Some(v) = host.book.v3().filter(|v| v.entry(id.as_str()).is_some()) else {
        return Vec::new();
    };
    let row = |id: &str, label, icon: Icon, run| Row {
        id: id.to_owned().into(),
        label: t(cx, label),
        icon: icon.into(),
        danger: false,
        checked: false,
        run,
        stays_open: false,
    };
    let mut extensions = super::entry_card_rows(target, host, cx);
    extensions.lead.extend(extra.lead.clone());
    extensions.before_danger.extend(extra.before_danger.clone());
    let mut out: Vec<Row> = extensions
        .lead
        .into_iter()
        .flat_map(|s| s.items)
        .map(Into::into)
        .collect();
    out.push(row(
        OPEN,
        keys::v3_shell::OPEN,
        Icon::ArrowIn,
        Some(open(host, target.clone())),
    ));
    if v.entry(id.as_str()).is_some_and(|e| e.level) {
        out.push(row(
            "entry-open-book",
            keys::v3_shell::BOOK_VIEW,
            Icon::OpenBook,
            Some(open(host, Target::Book(id.clone()))),
        ));
    }
    out.push(row(
        "entry-new",
        keys::v3_shell::NEW_ENTRY,
        Icon::Plus,
        super::entry_action(EntryAction::New, target, host, cx),
    ));
    if super::custom_templates_enabled(cx) {
        let edit = v
            .template_of(id.as_str())
            .and_then(|t| t.id.parse().ok())
            .map(|id| open(host, Target::Template(id)));
        out.push(row(
            "entry-edit-template",
            keys::v3_shell::EDIT_TEMPLATE,
            Icon::Edit,
            edit,
        ));
    }
    out.push(row(
        "entry-change-template",
        keys::v3_shell::CHANGE_TEMPLATE,
        Icon::Swap,
        super::entry_action(EntryAction::ChangeTemplate, target, host, cx),
    ));
    out.push(row(
        "entry-belong-to",
        keys::v3_shell::BELONG_TO,
        Icon::Folder,
        super::entry_action(EntryAction::BelongTo, target, host, cx),
    ));
    out.extend(
        extensions
            .before_danger
            .into_iter()
            .flat_map(|s| s.items)
            .map(Row::from),
    );
    let (weak, book, id) = (host.workspace.clone(), host.book_id.clone(), id.to_string());
    let trash: RunRow = Rc::new(move |_, cx| {
        if let Some(ws) = weak.upgrade() {
            ws.update(cx, |ws, cx| {
                if ws.book_id == book && ws.book.v3().is_some_and(|v| v.entry(&id).is_some()) {
                    ws.run_command("entry.trash", serde_json::json!({"book":book,"id":id}), cx);
                }
            });
        }
    });
    let mut trash = row(TRASH, keys::v3_shell::TRASH, Icon::Trash, Some(trash));
    trash.danger = true;
    out.push(trash);
    out.sort_by_key(|r| r.danger);
    out
}

pub fn body(
    id: &str,
    target: &Target,
    host: &PageMenuHost,
    extra: &CardRows,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    body_keyed(id, target, host, extra, None, window, cx)
}

/// [`body`], its rows walked by the keyboard when `keys` is given (KB): they
/// are lit by it, in [`rows`]' order, and a row that does nothing is passed
/// over.
const AUTO_LINK_ROW_ID: &str = "entry-toggle-auto-link";

fn render_card_action(
    prefix: &str,
    row: &Row,
    keys: Option<(&Entity<CardKeys>, usize)>,
) -> AnyElement {
    let mut action = CardAction::new(
        SharedString::from(format!("{prefix}-{}", row.id)),
        row.icon,
        row.label.clone(),
    )
    .current(row.checked);
    if let Some((keys, index)) = keys {
        action = action.keys(keys, index);
    }
    if row.danger {
        action = action.danger();
    }
    if let Some(run) = &row.run {
        let run = run.clone();
        action
            .on_click(move |_, window, cx| run(window, cx))
            .into_any_element()
    } else {
        div().opacity(0.4).child(action).into_any_element()
    }
}

pub fn body_keyed(
    id: &str,
    target: &Target,
    host: &PageMenuHost,
    extra: &CardRows,
    keys: Option<&Entity<CardKeys>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (mark, color) = host.book.mark(target);
    let mut body = CardBody::new(
        SharedString::from(format!("{id}-body")),
        host.book.title(target).unwrap_or_default().to_owned(),
    )
    .mark(mark, color);
    if let Target::Entry { id: entry_id, .. } = target
        && let Some(v) = host.book.v3()
        && v.entry(entry_id.as_str()).is_some()
    {
        let eid = entry_id.as_str();
        let words = v.entry_words(eid);
        let below_count = v
            .levels
            .get(eid)
            .map_or(0, |lvl| lvl.children.len() + lvl.members.len());
        if words > 0 {
            body = body.count(tf(cx, keys::shell_ui::WORDS_SHORT, &[("count", &words)]));
        } else if below_count > 0 {
            body = body.count(tf(
                cx,
                keys::v3_shell::ENTRY_COUNT,
                &[("count", &below_count)],
            ));
        }
        let mut meta_parts: Vec<String> = Vec::new();
        if let Some(tpl) = v.template_of(eid)
            && !tpl.name.trim().is_empty()
        {
            meta_parts.push(tpl.name.clone());
        }
        if let Some(status) = v.entry_status(eid) {
            let status_label = match status {
                "draft" => t(cx, keys::editor_top_bar::status::DRAFT).to_string(),
                "finished" => t(cx, keys::editor_top_bar::status::FINISHED).to_string(),
                "discarded" => t(cx, keys::editor_top_bar::status::DISCARDED).to_string(),
                "drifting" => t(cx, keys::editor_top_bar::status::DRIFTING).to_string(),
                "resting" => t(cx, keys::editor_top_bar::status::RESTING).to_string(),
                other => other.to_owned(),
            };
            meta_parts.push(status_label);
        }
        let aliases = v.entry_aliases(eid);
        if !aliases.is_empty() {
            meta_parts.push(aliases.join(" / "));
        }
        if !meta_parts.is_empty() {
            body = body.meta(meta_parts.join(" · "));
        }
    }
    let all = rows(target, host, extra, cx);
    if let Some(keys) = keys {
        let rows = all
            .iter()
            .map(|r| (r.id.clone(), r.run.is_some()))
            .collect();
        keys.update(cx, |k, _| k.set_rows(rows));
    }
    let build_section = |danger: bool| -> Vec<AnyElement> {
        all.iter()
            .enumerate()
            .filter(|(_, r)| r.danger == danger)
            .map(|(index, row)| render_card_action(id, row, keys.map(|k| (k, index))))
            .collect()
    };
    let primary_actions = build_section(false);
    if !primary_actions.is_empty() {
        body = body.section(primary_actions);
    }
    if let Target::Entry { id: entry_id, .. } = target
        && let Some(v) = host.book.v3()
        && let Some(entry) = v.entry(entry_id.as_str())
    {
        let eid = entry_id.as_str();
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let mut info_els: Vec<AnyElement> = Vec::new();
        if let Some(summary) = v.entry_summary(eid) {
            info_els.push(
                div()
                    .px(px(menu_tok::HOVER_CARD_PAD))
                    .py(px(2.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .line_clamp(3)
                    // The third row ends in 「…」 when the summary goes on; it
                    // ran past the card's edge (r1206).
                    .text_ellipsis()
                    .child(dr_ui::text::wrapped(summary.to_owned()))
                    .into_any_element(),
            );
        }
        enum PreviewVal {
            Text(String),
            Bool(bool),
        }
        let mut preview_rows: Vec<(String, PreviewVal)> = Vec::new();
        if let Some(tpl) = v.template_of(eid) {
            for m in &tpl.modules {
                if m.kind == "fields"
                    && let Some(vals) = entry.fields.get(&m.id)
                {
                    for def in &m.config.defs {
                        if preview_rows.len() >= 4 {
                            break;
                        }
                        if matches!(def.field_type.as_str(), "aliases" | "image")
                            || m.config.summary_field.as_deref() == Some(def.id.as_str())
                            || m.config.status_field.as_deref() == Some(def.id.as_str())
                            || m.config.color_field.as_deref() == Some(def.id.as_str())
                        {
                            continue;
                        }
                        let Some(val) = vals.get(&def.id) else {
                            continue;
                        };
                        let rendered = match val {
                            FieldValue::Text(t) if !t.trim().is_empty() => {
                                PreviewVal::Text(t.trim().to_owned())
                            }
                            FieldValue::Number(n) => PreviewVal::Text(n.to_string()),
                            FieldValue::Bool(b) => PreviewVal::Bool(*b),
                            FieldValue::List(xs) if !xs.is_empty() => {
                                PreviewVal::Text(xs.join(" · "))
                            }
                            _ => continue,
                        };
                        preview_rows.push((def.name.clone(), rendered));
                    }
                } else if m.kind == "kv"
                    && let Some(rows) = entry.kv.get(&m.id)
                {
                    for row in rows {
                        if preview_rows.len() >= 4 {
                            break;
                        }
                        if !row.key.trim().is_empty() && !row.value.trim().is_empty() {
                            preview_rows
                                .push((row.key.clone(), PreviewVal::Text(row.value.clone())));
                        }
                    }
                }
            }
        }
        for (k, val) in preview_rows {
            let value_el = match val {
                PreviewVal::Text(text) => div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.ink(2).solid())
                    .child(text)
                    .into_any_element(),
                PreviewVal::Bool(true) => div()
                    .flex()
                    .items_center()
                    .child(sand::icon(Icon::Check, 12.0, p.ink(2).solid()))
                    .into_any_element(),
                PreviewVal::Bool(false) => div()
                    .text_color(p.ink(4).solid())
                    .child("—")
                    .into_any_element(),
            };
            info_els.push(
                div()
                    .px(px(menu_tok::HOVER_CARD_PAD))
                    .py(px(2.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .child(
                        div()
                            .flex_none()
                            .text_color(p.ink(3).solid())
                            .child(format!("{k}:")),
                    )
                    .child(value_el)
                    .into_any_element(),
            );
        }
        if !info_els.is_empty() {
            body = body.section(info_els);
        }
    }
    let danger_actions = build_section(true);
    if !danger_actions.is_empty() {
        body = body.section(danger_actions);
    }
    let _ = window;
    body.into_any_element()
}

pub(crate) fn link_card_actions(
    entry_id: &str,
    ws: &Entity<crate::workspace::Workspace>,
    cx: &App,
) -> (Vec<AnyElement>, Vec<AnyElement>) {
    let Ok(id) = entry_id.parse() else {
        return (Vec::new(), Vec::new());
    };
    let target = Target::Entry { id, module: None };
    let host = PageMenuHost::of(ws, cx);
    let all = rows(&target, &host, &CardRows::default(), cx);
    let prefix = format!("link-card-{entry_id}");
    let build = |danger: bool| -> Vec<AnyElement> {
        all.iter()
            .filter(|r| r.danger == danger && r.id.as_ref() != AUTO_LINK_ROW_ID)
            .map(|row| render_card_action(&prefix, row, None))
            .collect()
    };
    (build(false), build(true))
}
