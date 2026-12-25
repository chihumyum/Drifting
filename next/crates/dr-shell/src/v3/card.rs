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

mod phone;
pub(crate) use phone::choice_line;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryAction {
    /// A new entry living under the entry (or beside it, when nothing can
    /// live under it).
    New,
    ChangeTemplate,
    BelongTo,
    /// 「移动到…」: where the entry lives, chosen from a list (2026-12-17).
    MoveTo,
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
    /// The single choice the row is one value of (the status field's name):
    /// such rows are drawn together under it, `checked` on the value held.
    pub choice: Option<SharedString>,
}
/// The row that puts the entry into Recently Deleted.
pub const TRASH: &str = "entry-trash";
/// The row that opens the entry (not on its own page's ⋯ menu).
pub const OPEN: &str = "entry-open";
/// The rows that set the entry's status: `entry-status-<value>`.
pub const STATUS: &str = "entry-status-";

/// What a status value is called: the built-in ones in the author's
/// language, any other as it is written.
pub fn status_label(value: &str, cx: &App) -> SharedString {
    use keys::editor_top_bar::status;
    match value {
        "draft" => t(cx, status::DRAFT),
        "finished" => t(cx, status::FINISHED),
        "discarded" => t(cx, status::DISCARDED),
        "drifting" => t(cx, status::DRIFTING),
        "resting" => t(cx, status::RESTING),
        other => other.to_owned().into(),
    }
}

/// The brush of a status value (0.1's), a plain disc for the author's own.
fn status_icon(value: &str) -> Icon {
    match value {
        "draft" => Icon::BrushLifted,
        "finished" => Icon::BrushLaid,
        "discarded" => Icon::BrushBroken,
        "drifting" => Icon::Fluff,
        "resting" => Icon::StoneSunk,
        _ => Icon::InkDisc,
    }
}

/// One row per value the entry's status field offers, the one it holds
/// checked; choosing another writes it (`module.set_field`, one step back).
fn status_rows(entry: &str, host: &PageMenuHost, cx: &App) -> Vec<Row> {
    let Some(f) = host.book.v3().and_then(|v| v.entry_status_field(entry)) else {
        return Vec::new();
    };
    let choice: SharedString = f.name.to_owned().into();
    f.options
        .iter()
        .map(|value| {
            let (weak, book) = (host.workspace.clone(), host.book_id.clone());
            let (entry, module, field, value_) = (
                entry.to_owned(),
                f.module.to_owned(),
                f.field.to_owned(),
                value.clone(),
            );
            let run: RunRow = Rc::new(move |_, cx| {
                let Some(ws) = weak.upgrade() else { return };
                ws.update(cx, |ws, cx| {
                    let held = ws.book.v3().and_then(|v| v.entry_status_field(&entry));
                    let Some(held) = held.filter(|_| ws.book_id == book) else {
                        return;
                    };
                    if held.module != module
                        || held.field != field
                        || held.value == Some(value_.as_str())
                    {
                        return;
                    }
                    ws.run_command(
                        "module.set_field",
                        serde_json::json!({
                            "book": book, "entry": entry, "module": module,
                            "field": field, "value": value_,
                        }),
                        cx,
                    );
                });
            });
            Row {
                id: format!("{STATUS}{value}").into(),
                label: status_label(value, cx),
                icon: status_icon(value).into(),
                danger: false,
                checked: f.value == Some(value.as_str()),
                run: Some(run),
                choice: Some(choice.clone()),
            }
        })
        .collect()
}
impl From<PageMenuItem> for Row {
    fn from(row: PageMenuItem) -> Self {
        Self {
            id: row.id,
            label: row.label,
            icon: row.icon,
            danger: row.danger,
            checked: row.checked,
            run: Some(row.run),
            choice: None,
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
        choice: None,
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
    out.push(row(
        "entry-move-to",
        keys::v3_shell::MOVE_TO,
        Icon::GateOut,
        super::entry_action(EntryAction::MoveTo, target, host, cx),
    ));
    out.extend(
        extensions
            .before_danger
            .into_iter()
            .flat_map(|s| s.items)
            .map(Row::from),
    );
    // The status's values: a section of their own below the actions.
    out.extend(status_rows(id.as_str(), host, cx));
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

/// How many fields a card shows of its entry.
const PREVIEW_ROWS: usize = 4;

/// A field's value on a card.
enum PreviewVal {
    Text(String),
    Bool(bool),
}

/// The fields a card shows of an entry, the first `most` that say anything:
/// not its summary, its status or its colour, which the card shows itself.
fn preview_rows(v: &crate::book::v3::BookV3, eid: &str, most: usize) -> Vec<(String, PreviewVal)> {
    let mut out: Vec<(String, PreviewVal)> = Vec::new();
    let Some(entry) = v.entry(eid) else {
        return out;
    };
    if let Some(tpl) = v.template_of(eid) {
        for m in &tpl.modules {
            if m.kind == "fields"
                && let Some(vals) = entry.fields.get(&m.id)
            {
                for def in &m.config.defs {
                    if out.len() >= most {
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
                        FieldValue::List(xs) if !xs.is_empty() => PreviewVal::Text(xs.join(" · ")),
                        _ => continue,
                    };
                    out.push((def.name.clone(), rendered));
                }
            } else if m.kind == "kv"
                && let Some(rows) = entry.kv.get(&m.id)
            {
                for row in rows {
                    if out.len() >= most {
                        break;
                    }
                    if !row.key.trim().is_empty() && !row.value.trim().is_empty() {
                        out.push((row.key.clone(), PreviewVal::Text(row.value.clone())));
                    }
                }
            }
        }
    }
    out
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
    if Theme::of(window, cx).touch() {
        return phone::body(id, target, host, extra, window, cx);
    }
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
            meta_parts.push(status_label(status, cx).to_string());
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
    let build_section = |danger: bool, choice: bool| -> Vec<AnyElement> {
        all.iter()
            .enumerate()
            .filter(|(_, r)| r.danger == danger && r.choice.is_some() == choice)
            .map(|(index, row)| render_card_action(id, row, keys.map(|k| (k, index))))
            .collect()
    };
    let primary_actions = build_section(false, false);
    if !primary_actions.is_empty() {
        body = body.section(primary_actions);
    }
    // A single choice is a section under its name, its values all shown and
    // the one held keeping its ring (0.1's status rows on the card).
    let choices = build_section(false, true);
    if let Some(name) = all.iter().find_map(|r| r.choice.clone())
        && !choices.is_empty()
    {
        let theme = Theme::of(window, cx);
        let mut section = vec![
            div()
                .id(SharedString::from(format!("{id}-choice")))
                .debug_selector(|| "entry-card-choice".into())
                .px(px(menu_tok::HOVER_CARD_PAD))
                .pb(px(2.0))
                .font_role(Role::Ui)
                .type_px(theme.scale.caption, theme.scale.line_caption)
                .text_color(theme.palette.ink(3).solid())
                .child(name)
                .into_any_element(),
        ];
        section.extend(choices);
        body = body.section(section);
    }
    if let Target::Entry { id: entry_id, .. } = target
        && let Some(v) = host.book.v3()
        && v.entry(entry_id.as_str()).is_some()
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
        for (k, val) in preview_rows(v, eid, PREVIEW_ROWS) {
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
    let danger_actions = build_section(true, false);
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
