//! Complete-entry history, separate from the frozen single-prose dialog.
use crate::{HistoryEvent, model};
use dr_i18n::{I18n, Locale, Platform, keys};
use dr_ui::{
    Theme,
    components::{Button, Dialog, Loading, scroll_within},
    sand::{self, Icon},
    style::DrStyled,
};
use dr_workspace::{Actor, Workspace, commands::v3::snapshots as api};
use gpui::{prelude::*, *};

#[path = "phone.rs"]
mod phone;
#[cfg(test)]
#[path = "phone_tests.rs"]
mod phone_tests;
#[cfg(test)]
#[path = "v3_tests.rs"]
pub(crate) mod tests;

pub struct EntryHistoryDialog {
    lib: Workspace,
    target: api::EntryIn,
    title: String,
    strings: I18n,
    points: Option<Vec<api::Point>>,
    summaries: std::collections::BTreeMap<String, (u64, String)>,
    preview: Option<api::PreviewOut>,
    selected: Option<String>,
    confirming: bool,
    busy: bool,
    /// What went wrong, as it is shown.
    error: Option<String>,
    task: Option<Task<()>>,
    known_seq: i64,
    pending_seq: i64,
    reads: u64,
    _events: dr_workspace::Subscription,
    _watch: Task<()>,
    focus: FocusHandle,
    restored: bool,
    /// The page a phone shows instead of the dialog.
    phone: Option<phone::Phone>,
}
impl EventEmitter<HistoryEvent> for EntryHistoryDialog {}
impl EntryHistoryDialog {
    pub fn is_busy(&self) -> bool {
        self.busy
    }
    pub fn reads(&self) -> u64 {
        self.reads
    }
    pub fn points(&self) -> Option<&[api::Point]> {
        self.points.as_deref()
    }
    pub fn new(
        lib: Workspace,
        target: api::EntryIn,
        title: String,
        locale: Locale,
        platform: Platform,
        cx: &mut Context<Self>,
    ) -> Self {
        let book = target.book.clone();
        let signal = std::sync::Arc::new(std::sync::Mutex::new((
            None::<i64>,
            None::<std::task::Waker>,
        )));
        let tx = signal.clone();
        let events = lib.subscribe(move |event| {
            if let dr_workspace::WsEvent::Checkpoints(c) = event
                && c.book.as_str() == book
            {
                let waker = {
                    let mut state = tx.lock().expect("checkpoint signal lock");
                    state.0 = Some(state.0.map_or(c.seq, |old| old.max(c.seq)));
                    state.1.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        });
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let seq = std::future::poll_fn(|cx| {
                    let mut state = signal.lock().expect("checkpoint signal lock");
                    if let Some(seq) = state.0.take() {
                        std::task::Poll::Ready(seq)
                    } else {
                        state.1 = Some(cx.waker().clone());
                        std::task::Poll::Pending
                    }
                })
                .await;
                if this.update(cx, |d, cx| d.on_checkpoints(seq, cx)).is_err() {
                    break;
                }
            }
        });
        let mut d = Self {
            lib,
            target,
            title,
            strings: I18n::new(locale, platform),
            points: None,
            summaries: std::collections::BTreeMap::new(),
            preview: None,
            selected: None,
            confirming: false,
            busy: false,
            error: None,
            task: None,
            known_seq: 0,
            pending_seq: 0,
            reads: 0,
            _events: events,
            _watch: watch,
            focus: cx.focus_handle(),
            restored: false,
            phone: dr_ui::touch::is_phone(cx).then(phone::Phone::new),
        };
        d.reload(cx);
        d
    }
    fn on_checkpoints(&mut self, seq: i64, cx: &mut Context<Self>) {
        self.pending_seq = self.pending_seq.max(seq);
        if !self.busy && self.pending_seq > self.known_seq {
            self.reload(cx);
        }
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        let (lib, target) = (self.lib.clone(), self.target.clone());
        // A phone's page lists no first lines: it reads the versions.
        let excerpts = if self.phone.is_some() { 0 } else { 30 };
        self.reads += 1;
        self.busy = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let (seq, result, summaries) = cx
                .background_executor()
                .spawn(async move {
                    let seq = lib
                        .library()
                        .head(&format!("checkpoints:{}", target.book))
                        .ok()
                        .flatten()
                        .map_or(0, |h| h.seq);
                    let list = lib
                        .run::<api::List>(&Actor::User, target.clone())
                        .map(|o| o.output);
                    let mut summaries = std::collections::BTreeMap::new();
                    if let Ok(points) = &list {
                        for pt in points.iter().take(excerpts) {
                            if let Ok(prev) = lib.run::<api::Preview>(
                                &Actor::User,
                                api::PointIn {
                                    target: target.clone(),
                                    point: pt.id.clone(),
                                },
                            ) {
                                summaries.insert(pt.id.clone(), point_summary(&prev.output));
                            }
                        }
                    }
                    (seq, list, summaries)
                })
                .await;
            this.update(cx, |d, cx| {
                d.busy = false;
                d.known_seq = d.known_seq.max(seq);
                match result {
                    Ok(p) => {
                        if d.selected
                            .as_ref()
                            .is_some_and(|sel| !p.iter().any(|pt| &pt.id == sel))
                        {
                            d.selected = None;
                            d.preview = None;
                            d.confirming = false;
                        }
                        d.points = Some(p);
                        d.summaries = summaries;
                    }
                    Err(e) => d.unread(&e),
                }
                d.points_read(cx);
                if d.pending_seq > d.known_seq {
                    d.reload(cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }
    pub fn select(&mut self, point: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.selected = Some(point.clone());
        self.preview = None;
        self.confirming = false;
        self.error = None;
        self.read_version(point, cx);
    }
    fn read_version(&mut self, point: String, cx: &mut Context<Self>) {
        self.busy = true;
        let (lib, target) = (self.lib.clone(), self.target.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    lib.run::<api::Preview>(&Actor::User, api::PointIn { target, point })
                        .map(|o| o.output)
                })
                .await;
            this.update(cx, |d, cx| {
                d.busy = false;
                match result {
                    Ok(p) => d.preview = Some(p),
                    Err(e) => d.unread(&e),
                }
                if d.pending_seq > d.known_seq {
                    d.reload(cx);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        self.preview = None;
        self.selected = None;
        self.confirming = false;
        let (lib, target) = (self.lib.clone(), self.target.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { lib.run::<api::Create>(&Actor::User, target) })
                .await;
            this.update(cx, |d, cx| {
                d.busy = false;
                match result {
                    Ok(_) => d.reload(cx),
                    Err(e) => {
                        log::warn!("a version was not saved: {e}");
                        d.error = Some(d.strings.t(keys::common::SAVE_FAILED).to_owned());
                        d.points_read(cx);
                        if d.pending_seq > d.known_seq {
                            d.reload(cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
    pub fn restore(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(preview) = &self.preview else {
            return;
        };
        if !self.confirming {
            self.confirming = true;
            cx.notify();
            return;
        }
        let input = api::RestoreIn {
            point: api::PointIn {
                target: self.target.clone(),
                point: preview.point.id.clone(),
            },
            expected: preview.expected.clone(),
        };
        self.busy = true;
        let lib = self.lib.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { lib.run::<api::Restore>(&Actor::User, input) })
                .await;
            this.update(cx, |d, cx| {
                d.busy = false;
                d.confirming = false;
                match result {
                    Ok(_) => {
                        d.error = None;
                        d.restored = true;
                        // The entry has the name it had then.
                        if let Some(preview) = d.preview.take() {
                            d.title = preview.point.title;
                        }
                        d.selected = None;
                        cx.emit(HistoryEvent::Restored {
                            doc: format!("entry:{}", d.target.entry),
                        });
                        if d.phone.is_some() {
                            // Back to the page, which is that version now.
                            cx.emit(HistoryEvent::Close);
                        } else {
                            d.reload(cx);
                        }
                    }
                    Err(e) => {
                        d.error = Some(not_restored(&d.strings, &e));
                        d.refused(cx);
                        // A refused restore never retries silently. Where the
                        // book changed meanwhile, the version is read against
                        // what it says now, and the author asked once more:
                        // with the old preview every further try was refused.
                        if matches!(e, dr_workspace::WsError::Conflict(_))
                            && let Some(preview) = &d.preview
                        {
                            d.read_version(preview.point.id.clone(), cx);
                        } else if d.pending_seq > d.known_seq {
                            d.reload(cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
    /// The saved versions, or one of them, cannot be read. Nothing was done
    /// to the entry.
    fn unread(&mut self, error: &dr_workspace::WsError) {
        log::warn!("the saved versions could not be read: {error}");
        self.error = Some(self.strings.t(keys::entry_snapshot::UNREADABLE).to_owned());
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(HistoryEvent::Close);
        } else if let Some(phone) = &mut self.phone {
            // A finger took the page off already: once what it does is done.
            phone.left = true;
        }
    }
}

/// What a restore that stored nothing says: which name is another entry's
/// by now, that the book changed meanwhile, or that it is worth another try.
/// The error's own words are the log's.
pub(crate) fn not_restored(strings: &I18n, error: &dr_workspace::WsError) -> String {
    log::warn!("the version could not be restored: {error}");
    if let dr_workspace::WsError::Violation(v) = error
        && let Some(clash) = &v.clash
    {
        return strings.fmt(
            keys::entry_snapshot::NAME_TAKEN,
            &[("name", &clash.name), ("other", &clash.other_title)],
        );
    }
    let key = match error {
        dr_workspace::WsError::Conflict(_) => keys::entry_snapshot::CHANGED,
        _ => keys::entry_snapshot::NOT_RESTORED,
    };
    strings.t(key).to_owned()
}

impl Focusable for EntryHistoryDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for EntryHistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phone.is_some() {
            let page = self.render_page(window, cx);
            return div()
                .absolute()
                .inset_0()
                .track_focus(&self.focus)
                // The card over the page first, as Back does (X-r4c-8).
                .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        window.defer(cx, |window, cx| {
                            dr_ui::touch::back(window, cx);
                        });
                        cx.stop_propagation();
                    }
                }))
                .child(page);
        }
        let theme = Theme::of(window, cx);
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let mut content = div().flex().flex_col().gap(px(rail.card_pad_y));
        let entity = cx.entity();
        let save = entity.clone();
        content = content.child(
            Button::new(
                "entry-history-save",
                self.strings.t(keys::entry_snapshot::SAVE),
            )
            .disabled(self.busy)
            .on_click(move |_, _, cx| save.update(cx, |d, cx| d.save(cx))),
        );
        if self.points.is_none() && self.busy {
            content = content.child(Loading::new("entry-history-loading"));
        }
        let most = (f32::from(window.viewport_size().height) - 250.0).max(160.0);
        let mut list = scroll_within("entry-history-list", most, window, cx)
            .flex()
            .flex_col()
            .gap(px(rail.card_gap - 2.0));
        if let Some(points) = &self.points {
            if points.is_empty() {
                list = list.child(self.strings.t(keys::entry_snapshot::EMPTY));
            }
            for (i, point) in points.iter().enumerate() {
                let select = entity.clone();
                let id = point.id.clone();
                let summary = self.summaries.get(&point.id);
                let header = match summary {
                    Some((words, _)) if *words > 0 => format!(
                        "{} · {} · {}",
                        model::stamp(point.ts, model::now_ms()),
                        point.title,
                        self.strings
                            .fmt(keys::shell_ui::WORDS_SHORT, &[("count", words)]),
                    ),
                    _ => format!(
                        "{} · {}",
                        model::stamp(point.ts, model::now_ms()),
                        point.title
                    ),
                };
                let excerpt = summary
                    .map(|(_, ex)| ex.as_str())
                    .filter(|ex| !ex.is_empty());
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap(px((rail.row_gap - 2.0).max(1.0)))
                    .child(
                        Button::new(
                            ElementId::Name(format!("entry-history-point-{i}").into()),
                            header,
                        )
                        .text()
                        .disabled(self.busy)
                        .on_click(move |_, _, cx| {
                            select.update(cx, |d, cx| d.select(id.clone(), cx))
                        }),
                    );
                if let Some(ex) = excerpt {
                    row = row.child(
                        div()
                            .pl(px(rail.card_pad_x))
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .truncate()
                            .child(ex.to_owned()),
                    );
                }
                list = list.child(row);
                if let Some(preview) = self.preview.as_ref().filter(|v| v.point.id == point.id) {
                    let mut detail = scroll_within(
                        ElementId::Name(format!("entry-history-preview-{i}").into()),
                        crate::PREVIEW_MAX_HEIGHT,
                        window,
                        cx,
                    )
                    .flex()
                    .flex_col()
                    .gap(px(rail.item_gap));
                    for (section, (label, value)) in preview_entries(preview, &self.strings)
                        .into_iter()
                        .enumerate()
                    {
                        let content_el = match value {
                            PreviewValue::Text(text) => div()
                                .id(ElementId::Name(
                                    format!("entry-history-content-{i}-{section}").into(),
                                ))
                                .role(gpui::Role::Label)
                                .aria_label(text.clone())
                                .child(text),
                            PreviewValue::Bool(true) => div()
                                .id(ElementId::Name(
                                    format!("entry-history-content-{i}-{section}").into(),
                                ))
                                .role(gpui::Role::Label)
                                .aria_label("true")
                                .flex()
                                .items_center()
                                .child(sand::icon(Icon::Check, 12.0, p.ink(2).solid())),
                            PreviewValue::Bool(false) => div()
                                .id(ElementId::Name(
                                    format!("entry-history-content-{i}-{section}").into(),
                                ))
                                .role(gpui::Role::Label)
                                .aria_label("false")
                                .text_color(p.ink(4).solid())
                                .child("—"),
                        };
                        detail = detail
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("entry-history-label-{i}-{section}").into(),
                                    ))
                                    .role(gpui::Role::Label)
                                    .aria_label(label.clone())
                                    .text_color(p.ink(2).solid())
                                    .child(label),
                            )
                            .child(content_el);
                    }
                    let mut body = div()
                        .flex()
                        .flex_col()
                        .gap(px(rail.card_pad_y))
                        .child(detail);
                    let restore = entity.clone();
                    body = body.child(
                        Button::new(
                            "entry-history-restore",
                            self.strings.t(if self.confirming {
                                keys::snapshot_history::CONFIRM_RESTORE
                            } else {
                                keys::snapshot_history::RESTORE
                            }),
                        )
                        .disabled(self.busy)
                        .on_click(move |_, _, cx| restore.update(cx, |d, cx| d.restore(cx))),
                    );
                    if self.confirming {
                        let cancel = entity.clone();
                        body = body.child(
                            Button::new(
                                "entry-history-cancel",
                                self.strings.t(keys::common::CANCEL),
                            )
                            .text()
                            .disabled(self.busy)
                            .on_click(move |_, _, cx| {
                                cancel.update(cx, |d, cx| {
                                    d.confirming = false;
                                    cx.notify();
                                })
                            }),
                        );
                    }
                    list = list.child(body);
                }
            }
        }
        content = content.child(list);
        let mut dialog = Dialog::new("entry-history-dialog", self.title.clone())
            .eyebrow(self.strings.t(keys::entry_snapshot::TITLE))
            .width(crate::WIDTH)
            .body(content)
            .on_close(move |_, cx| entity.update(cx, |d, cx| d.close(cx)));
        if let Some(error) = &self.error {
            dialog = dialog.status(
                div()
                    .debug_selector(|| "entry-history-error".into())
                    .text_color(p.danger.solid())
                    .child(error.clone()),
            );
        } else if self.restored {
            dialog = dialog.status(
                div()
                    .debug_selector(|| "entry-history-restored".into())
                    .child(self.strings.t(keys::snapshot_history::RESTORE_SUCCESS)),
            );
        }
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|d, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    d.close(cx);
                }
                cx.stop_propagation();
            }))
            .child(dialog)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreviewValue {
    Text(String),
    Bool(bool),
}

/// Display historical definitions and stored content, without current-template
/// filtering. Unnamed retained modules still show all their content.
fn preview_entries(p: &api::PreviewOut, strings: &dr_i18n::I18n) -> Vec<(String, PreviewValue)> {
    let mut out: Vec<_> = preview_bodies(p)
        .into_iter()
        .map(|(name, text)| (name, PreviewValue::Text(text)))
        .collect();
    out.extend(preview_facts(p, strings));
    out
}

fn preview_modules(p: &api::PreviewOut) -> &[dr_workspace::commands::v3::types::ModuleSpec] {
    p.template
        .as_ref()
        .map(|t| t.modules.as_slice())
        .unwrap_or_default()
}

fn module_name(p: &api::PreviewOut, id: &str) -> String {
    preview_modules(p)
        .iter()
        .find(|m| m.id == id)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| id.to_owned())
}

/// Each body once, by its module's name.
fn preview_bodies(p: &api::PreviewOut) -> Vec<(String, String)> {
    p.bodies
        .iter()
        .map(|b| {
            let module = b.doc.rsplit('/').next().unwrap_or_default();
            (module_name(p, module), b.text.clone())
        })
        .collect()
}

/// Everything the entry kept beside its bodies.
fn preview_facts(p: &api::PreviewOut, strings: &dr_i18n::I18n) -> Vec<(String, PreviewValue)> {
    let modules = preview_modules(p);
    let name = |id: &str| module_name(p, id);
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    let mut out = Vec::new();
    if let Some(fields) = p.metadata.get("fields").and_then(|v| v.as_object()) {
        for (module, values) in fields {
            if let Some(values) = values.as_object() {
                for (id, value) in values {
                    let def = modules
                        .iter()
                        .find(|m| &m.id == module)
                        .and_then(|m| m.config.defs.iter().find(|d| &d.id == id));
                    let is_enum = def.map_or(id == "status", |d| {
                        matches!(d.field_type.as_str(), "select" | "multi_select")
                    });
                    let Some(rendered) = format_field_value(value, is_enum, strings) else {
                        continue;
                    };
                    let label = def.map(|d| d.name.clone()).unwrap_or_else(|| id.clone());
                    out.push((label, rendered));
                }
            }
        }
    }
    for (key, rows) in p.metadata.iter().filter(|(k, _)| k.starts_with("kv:")) {
        if let Some(rows) = rows.as_object() {
            for value in rows.values() {
                let k_str = value
                    .get("key")
                    .map(&text)
                    .unwrap_or_else(|| name(&key[3..]));
                let v_str = value.get("value").map(&text).unwrap_or_default();
                if !k_str.trim().is_empty() || !v_str.trim().is_empty() {
                    out.push((k_str, PreviewValue::Text(v_str)));
                }
            }
        }
    }
    if let Some(patches) = p.records.get("patches") {
        for row in patches.values() {
            out.push((
                row.get("title").map(&text).unwrap_or_default(),
                PreviewValue::Text(row.get("body").map(&text).unwrap_or_default()),
            ));
        }
    }
    if let Some(grids) = p.records.get("plot_grids") {
        for (id, row) in grids {
            if let Some(cells) = row.get("cells").and_then(|v| v.as_object()) {
                let joined = cells
                    .values()
                    .map(&text)
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if !joined.is_empty() {
                    out.push((
                        name(id.rsplit('/').next().unwrap_or_default()),
                        PreviewValue::Text(joined),
                    ));
                }
            }
        }
    }
    out
}

fn option_label(raw: &str, strings: &dr_i18n::I18n) -> String {
    use dr_i18n::keys::editor_top_bar::status;
    let key = match raw {
        "draft" => status::DRAFT,
        "finished" => status::FINISHED,
        "discarded" => status::DISCARDED,
        "drifting" => status::DRIFTING,
        "resting" => status::RESTING,
        _ => return raw.to_owned(),
    };
    strings.t(key).to_owned()
}

fn format_field_value(
    v: &serde_json::Value,
    is_enum: bool,
    strings: &dr_i18n::I18n,
) -> Option<PreviewValue> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(b) => Some(PreviewValue::Bool(*b)),
        serde_json::Value::String(s) => {
            let rendered = if is_enum {
                option_label(s, strings)
            } else {
                s.clone()
            };
            (!rendered.trim().is_empty()).then_some(PreviewValue::Text(rendered))
        }
        serde_json::Value::Array(items) => {
            let rendered = items
                .iter()
                .filter_map(|x| x.as_str())
                .map(|s| {
                    if is_enum {
                        option_label(s, strings)
                    } else {
                        s.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join(" · ");
            (!rendered.trim().is_empty()).then_some(PreviewValue::Text(rendered))
        }
        serde_json::Value::Number(n) => Some(PreviewValue::Text(n.to_string())),
        other => {
            let rendered = other.to_string();
            (!rendered.trim().is_empty()).then_some(PreviewValue::Text(rendered))
        }
    }
}

fn point_summary(p: &api::PreviewOut) -> (u64, String) {
    let mut words = 0u64;
    let mut excerpt = String::new();
    for b in &p.bodies {
        words += dr_text::count_words(&b.text);
        if excerpt.is_empty() {
            let clean: String = b.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !clean.is_empty() {
                let chars: Vec<char> = clean.chars().collect();
                if chars.len() > 120 {
                    excerpt = chars[..120].iter().collect::<String>() + "…";
                } else {
                    excerpt = clean;
                }
            }
        }
    }
    (words, excerpt)
}

#[cfg(test)]
mod preview_value_tests {
    use super::{PreviewValue, format_field_value};
    use serde_json::json;

    #[test]
    fn boolean_fields_decode_as_typed_booleans_for_sand_icon_rendering() {
        let strings = dr_i18n::I18n::new(dr_i18n::Locale::En, dr_i18n::Platform::Mac);
        assert_eq!(
            format_field_value(&json!(true), false, &strings),
            Some(PreviewValue::Bool(true))
        );
        assert_eq!(
            format_field_value(&json!(false), false, &strings),
            Some(PreviewValue::Bool(false))
        );
        assert_eq!(format_field_value(&json!(null), false, &strings), None);
    }
}
