//! 「字段」 under an element's text: the 0.1 client's `KvEditor`.
//!
//! - One slip of resting glass per field (no fill, no line between the key
//!   and the value); while the caret is in it, the whole slip is the still
//!   selected glass. The key is index type, the value the text's face; the
//!   value wraps. A × at the row's end shows under the pointer or while the
//!   caret is in the row.
//! - Leaving the key or the value saves that field (F3 `element.update`
//!   `put_fields`); a row whose key and value are both blank goes (a stored
//!   one is removed). × removes at once. Fields keep their order.
//! - 「新增字段」 at the right of the module's title row on the entry page
//!   (the module's head action; it had a second title row of its own, 「字段」
//!   under 「字段」, before UP) opens a blank row at the end and puts the
//!   caret in its key (only the caret, when the last row is already blank).
//!   An empty table shows nothing but that action.
//! - No key is checked against the others (the 0.1 editor did not either).

use std::rc::Rc;

use dr_i18n::keys;
use dr_shell::book::Book;
use dr_shell::{Services, Workspace, hint, t};
use dr_ui::{
    Theme,
    fonts::Role,
    glass::{self, Kind as GlassKind, Mode, Spec, Tone},
    input::{
        area::TextArea,
        field::{FieldEvent, TextField},
        tab_through,
    },
    sand::{self, Icon},
    style::DrStyled,
};
use dr_view_page::settlement::{self, Drafts, Drain};
use dr_workspace::{Workspace as Library, dto::FieldInfo};
use gpui::{
    AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};

pub(crate) mod guarded;
mod module;
pub mod v3;

use crate::page;

/// A row's key column, px: this wide while the row has room for it and
/// [`VALUE_ROOM`] beside it. On a narrower slip (the detail sheet beside a
/// filled canvas, a narrow page) the key gives way first, down to
/// [`KEY_LEAST`] (the typed fields' key column, `v3::KEY_WIDTH`) or the
/// widest key's text, whichever is wider, and only then the value (r1206
/// FH: in the sheet the value was some 54 px, one word a line).
pub const KEY_WIDTH: f32 = 140.0;
pub const KEY_LEAST: f32 = v3::KEY_WIDTH;
/// A key's type, px: the index face at this size, on an 18 px line.
const KEY_TYPE: f32 = 12.0;
/// What a key column keeps past its widest key's text: the 2 px a field
/// keeps its caret in from its end, and a pixel for the layout's rounding.
const KEY_CARET: f32 = 3.0;
/// The value's room before the key gives any of its own.
pub const VALUE_ROOM: f32 = 200.0;
/// The row's padding at its sides, and the gap between what it holds.
const ROW_PAD_LEFT: f32 = 10.0;
const ROW_PAD_RIGHT: f32 = 6.0;
const ROW_GAP: f32 = 10.0;
/// The comment button and the ×, each this wide.
const ROW_BUTTON: f32 = 18.0;
/// On a phone.
const PHONE_BUTTON: f32 = 36.0;
/// A row with all it holds at their widths ([`KEY_WIDTH`], [`VALUE_ROOM`]):
/// below this the column's gutters give way before the row does.
pub const ROW_ROOM: f32 =
    ROW_PAD_LEFT + KEY_WIDTH + VALUE_ROOM + 2.0 * ROW_BUTTON + 3.0 * ROW_GAP + ROW_PAD_RIGHT;
/// A flex shrink factor that makes an item give its room before its
/// neighbours give any of theirs (theirs is 1, and the share each gives is
/// its factor times its basis).
pub(crate) const GIVES_WAY_FIRST: f32 = 1000.0;

struct Row {
    /// Made `n`-th: its element ids carry it.
    n: usize,
    /// The stored field's id; `None` until a new row is stored and comes back.
    id: Option<String>,
    key: Entity<TextField>,
    value: Entity<TextArea>,
    /// What is stored for this row (or was last sent).
    stored: (String, String),
    draft: (String, String),
    /// Sent as a new field, not back yet: no further writes until it is.
    pending: bool,
    failed: bool,
    awaiting: bool,
    queued: bool,
    module_new: bool,
    removing: bool,
    _subs: [Subscription; 2],
}

/// Whose fields: an element's or a storyline's (the same `KvEditor` in the
/// 0.1 client).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    Module { entry: String, module: String },
}

/// An element's or a storyline's fields.
pub struct Fields {
    ws: WeakEntity<Workspace>,
    lib: Option<Library>,
    pub owner: Owner,
    /// Space under the section (it ends the page); off when more sections
    /// follow it.
    last: bool,
    book: Rc<Book>,
    rows: Vec<Row>,
    /// Makes each new row's element ids unique.
    made: usize,
    _ws: Option<Subscription>,
    module_rows: Vec<FieldInfo>,
    module_reading: bool,
    module_stale: bool,
    module_epoch: u64,
    module_registered: bool,
    _review_focus: Subscription,
}

impl Fields {
    pub fn new(
        owner: Owner,
        last: bool,
        ws: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Fields {
        let lib = cx.try_global::<Services>().and_then(|s| s.library.clone());
        let review_focus = cx.observe_global::<dr_shell::ReviewFocus>(|_, cx| cx.notify());
        cx.spawn(async move |this, cx| this.update(cx, |f, cx| f.follow(cx)).ok())
            .detach();
        Fields {
            ws,
            lib,
            owner,
            last,
            book: Rc::default(),
            rows: Vec::new(),
            made: 0,
            _ws: None,
            module_rows: Vec::new(),
            module_reading: false,
            module_stale: false,
            module_epoch: 0,
            module_registered: false,
            _review_focus: review_focus,
        }
    }

    pub fn for_module(host: dr_shell::v3::ModuleHost, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new(
            Owner::Module {
                entry: host.entry,
                module: host.module.id,
            },
            false,
            host.page.workspace,
            cx,
        );
        view.lib = Some(host.page.library);
        view.book = host.page.book;
        view.reload_module(cx);
        view
    }

    pub fn refresh_module(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        self.book = book;
        self.reload_module(cx);
        cx.notify();
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.upgrade() else {
            return;
        };
        self.book = ws.read(cx).book.clone();
        self._ws = Some(cx.observe(&ws, |f, ws, cx| {
            let book = ws.read(cx).book.clone();
            if !Rc::ptr_eq(&book, &f.book) {
                f.book = book;
                f.reload_module(cx);
                cx.notify();
            }
        }));
        cx.notify();
    }

    /// The rows' key and value fields, in order (tests).
    pub fn rows(&self) -> Vec<(Option<String>, Entity<TextField>, Entity<TextArea>)> {
        self.rows
            .iter()
            .map(|r| (r.id.clone(), r.key.clone(), r.value.clone()))
            .collect()
    }

    fn stored(&self) -> Vec<FieldInfo> {
        self.module_rows.clone()
    }

    fn row_focused(row: &Row, window: &Window, cx: &gpui::App) -> bool {
        row.key.focus_handle(cx).is_focused(window) || row.value.focus_handle(cx).is_focused(window)
    }

    /// The narrowest the key column gives way to, px: the widest key's
    /// text (a key not written yet, its hint) and [`KEY_CARET`], between
    /// [`KEY_LEAST`] and [`KEY_WIDTH`]. A key's field keeps its caret, at
    /// the key's end, in view, so a column narrower than its key showed
    /// the key's tail (r1206 FH: 「irst mentioned」 in the sheet). Measured
    /// as the rows are drawn, so it is never a frame late.
    fn key_least(&self, window: &Window, cx: &gpui::App) -> f32 {
        let font = Role::Index.font(gpui::FontWeight::NORMAL);
        let widest = self
            .rows
            .iter()
            .map(|row| {
                let field = row.key.read(cx);
                let text: SharedString = match field.display_text() {
                    text if text.is_empty() => field.placeholder_text(cx),
                    text => text.into(),
                };
                if text.is_empty() {
                    return 0.0;
                }
                let run = gpui::TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(text, px(KEY_TYPE), &[run], None);
                f32::from(line.width)
            })
            .fold(0.0, f32::max);
        (widest.ceil() + KEY_CARET).clamp(KEY_LEAST, KEY_WIDTH)
    }

    fn make_row(
        &mut self,
        id: Option<String>,
        key: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Row {
        self.made += 1;
        let n = self.made;
        let key_hint = hint(keys::kv_editor::KEY_PLACEHOLDER);
        let value_hint = hint(keys::kv_editor::VALUE_PLACEHOLDER);
        let k = key.clone();
        let key_field = cx.new(|cx| {
            TextField::new(ElementId::Name(format!("field-key-{n}").into()), window, cx)
                .bare()
                .placeholder(key_hint)
                .with_text(k)
        });
        let v = value.clone();
        let value_field = cx.new(|cx| {
            TextArea::new(
                ElementId::Name(format!("field-value-{n}").into()),
                window,
                cx,
            )
            .placeholder(value_hint)
            .with_text(v)
        });
        let on_key = cx.subscribe_in(&key_field, window, move |f, field, e, window, cx| {
            if matches!(f.owner, Owner::Module { .. })
                && let FieldEvent::Changed(value) = e
                && let Some(ix) = f.row_ix(n)
            {
                if settlement::accepts(cx) {
                    f.rows[ix].draft.0 = value.clone();
                } else {
                    field.update(cx, |a, cx| a.set_text(f.rows[ix].draft.0.clone(), cx));
                }
            }
            if matches!(e, FieldEvent::Blurred) {
                f.commit(n, window, cx);
            }
        });
        let on_value = cx.subscribe_in(&value_field, window, move |f, field, e, window, cx| {
            if matches!(f.owner, Owner::Module { .. })
                && let FieldEvent::Changed(value) = e
                && let Some(ix) = f.row_ix(n)
            {
                if settlement::accepts(cx) {
                    f.rows[ix].draft.1 = value.clone();
                } else {
                    field.update(cx, |a, cx| a.set_text(f.rows[ix].draft.1.clone(), cx));
                }
            }
            if matches!(e, FieldEvent::Blurred) {
                f.commit(n, window, cx);
            }
        });
        Row {
            n,
            module_new: id.is_none(),
            removing: false,
            id,
            key: key_field,
            value: value_field,
            draft: (key.clone(), value.clone()),
            stored: (key, value),
            pending: false,
            failed: false,
            awaiting: false,
            queued: false,
            _subs: [on_key, on_value],
        }
    }

    /// The row made `n`-th.
    fn row_ix(&self, n: usize) -> Option<usize> {
        self.rows.iter().position(|r| r.n == n)
    }

    /// Saves a row the caret left.
    fn commit(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_module(n, false, window, cx);
    }

    /// Removes a row (its ×).
    pub fn remove(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.rows.len() {
            self.remove_module(ix, false, cx);
        }
    }

    /// 「新增字段」: a blank row at the end (or the last one, if blank), the
    /// caret in its key.
    pub fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.owner, Owner::Module { .. }) && !settlement::accepts(cx) {
            return;
        }
        let last_blank = self.rows.last().is_some_and(|r| {
            r.id.is_none()
                && r.key.read(cx).text().trim().is_empty()
                && r.value.read(cx).text().trim().is_empty()
        });
        if !last_blank {
            let row = self.make_row(None, String::new(), String::new(), window, cx);
            self.rows.push(row);
        }
        if let Some(row) = self.rows.last() {
            row.key.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Lines the rows up with the stored fields: a stored field's row takes
    /// a new stored value unless the caret is in it; a new row that came
    /// back takes its id; rows of fields removed elsewhere go.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stored = self.stored();
        let mut rows = std::mem::take(&mut self.rows);
        let mut next = Vec::with_capacity(stored.len());
        let mut resave = Vec::new();
        for field in &stored {
            let pair = (field.key.clone(), field.value.clone());
            let found = rows
                .iter()
                .position(|r| r.id.as_deref() == Some(field.id.as_str()))
                .or_else(|| {
                    rows.iter()
                        .position(|r| r.id.is_none() && r.pending && r.stored == pair)
                });
            match found {
                Some(i) => {
                    let mut row = rows.remove(i);
                    row.id = Some(field.id.clone());
                    if !matches!(self.owner, Owner::Module { .. }) {
                        row.pending = false;
                    }
                    if row.stored == pair {
                        row.awaiting = false;
                    }
                    if row.stored != pair
                        && !row.pending
                        && !row.failed
                        && !row.awaiting
                        && (!matches!(self.owner, Owner::Module { .. })
                            || (row.key.read(cx).text(), row.value.read(cx).text()) == row.stored)
                        && !Self::row_focused(&row, window, cx)
                    {
                        let (k, v) = pair.clone();
                        row.key.update(cx, |f, cx| f.set_text(k, cx));
                        row.value.update(cx, |f, cx| f.set_text(v, cx));
                        row.draft = pair.clone();
                        row.stored = pair;
                    }
                    if matches!(self.owner, Owner::Module { .. })
                        && !row.failed
                        && row.queued
                        && !row.pending
                        && !Self::row_focused(&row, window, cx)
                        && (row.key.read(cx).text(), row.value.read(cx).text()) != row.stored
                    {
                        resave.push(row.n);
                    }
                    next.push(row);
                }
                None => {
                    let row = self.make_row(
                        Some(field.id.clone()),
                        field.key.clone(),
                        field.value.clone(),
                        window,
                        cx,
                    );
                    next.push(row);
                }
            }
        }
        // Rows not stored: new ones stay; stored ones removed elsewhere go,
        // unless the caret is in them.
        for row in rows {
            if row.id.is_none()
                || Self::row_focused(&row, window, cx)
                || (matches!(self.owner, Owner::Module { .. })
                    && (row.pending
                        || row.awaiting
                        || row.failed
                        || (row.key.read(cx).text(), row.value.read(cx).text()) != row.stored))
            {
                next.push(row);
            }
        }
        self.rows = next;
        for n in resave {
            self.commit(n, window, cx);
        }
    }
}

impl Render for Fields {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.module_registered
            && matches!(self.owner, Owner::Module { .. })
            && let Some(lib) = &self.lib
        {
            settlement::register(lib, window.window_handle(), cx);
            self.module_registered = true;
        }
        self.sync(window, cx);
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let look = page::look(cx);
        let entity = cx.entity();
        let remove_label = t(cx, keys::kv_editor::REMOVE_ROW);
        let key_least = self.key_least(window, cx);
        // On a phone a row's name has the line over its value, with the
        // row's buttons at its end.
        let phone = theme.touch();
        let button = if phone { PHONE_BUTTON } else { ROW_BUTTON };
        let mut list = div().flex().flex_col().gap(px(6.0));
        for (ix, row) in self.rows.iter().enumerate() {
            let focused = Self::row_focused(row, window, cx);
            let retry_n = row.n;
            let group: SharedString = format!("field-row-{}", row.n).into();
            let Owner::Module { module, .. } = &self.owner;
            let selector = format!("kv-{module}-{ix}");
            let remove = {
                let entity = entity.clone();
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                    entity.update(cx, |f, cx| f.remove(ix, cx))
                }
            };
            let kv_target = match (&self.owner, row.id.as_ref()) {
                (Owner::Module { entry, module }, Some(rid)) => {
                    Some((entry.clone(), module.clone(), rid.clone()))
                }
                _ => None,
            };
            let kv_ul = kv_target.as_ref().and_then(|(entry, module, rid)| {
                let ids = self
                    .book
                    .v3()
                    .map(|b| b.kv_row_comments(entry, module, rid))
                    .unwrap_or_default();
                dr_shell::comment_underline(
                    ElementId::Name(format!("{group}-ul").into()),
                    ids,
                    self.ws.clone(),
                    cx,
                )
            });
            let value_focus = row.value.focus_handle(cx);
            let comment_btn = kv_target.clone().map(|(entry, module, rid)| {
                let ws = self.ws.clone();
                let ret = value_focus.clone();
                let label = t(cx, keys::v3_review::WRITE_COMMENT);
                div()
                    .id(ElementId::Name(format!("{group}-comment").into()))
                    .size(px(button))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .map(|el| {
                        if focused {
                            el
                        } else {
                            el.invisible().group_hover(group.clone(), |st| st.visible())
                        }
                    })
                    .on_click(move |e, window, cx| {
                        cx.stop_propagation();
                        if let Some(ws) = ws.upgrade() {
                            let pos = e.position();
                            let entry = entry.clone();
                            let module = module.clone();
                            let rid = rid.clone();
                            let ret = ret.clone();
                            ws.update(cx, |ws, cx| {
                                ws.open_part_composer(
                                    &entry,
                                    &module,
                                    dr_workspace::dto::CommentPartDto::KvRow { row: rid },
                                    Some(pos),
                                    Some(ret),
                                    window,
                                    cx,
                                );
                            });
                        }
                    })
                    .child(sand::icon(
                        Icon::CommentPlus,
                        if phone { 17.0 } else { 11.0 },
                        p.ink(4).solid(),
                    ))
            });
            // Its buttons show while the caret is in the row; a finger held
            // on the row writes the comment whether it is or not.
            let held = kv_target.clone().filter(|_| phone).map(|target| {
                let ws = self.ws.clone();
                dr_ui::touch::on_hold(move |e, window, cx| {
                    let (entry, module, row) = target.clone();
                    let at = e.start_position;
                    ws.update(cx, |ws, cx| {
                        ws.open_part_composer(
                            &entry,
                            &module,
                            dr_workspace::dto::CommentPartDto::KvRow { row },
                            Some(at),
                            None,
                            window,
                            cx,
                        );
                    })
                    .ok();
                })
            });
            let ws_action = self.ws.clone();
            let kv_action = kv_target;
            let focus_action = value_focus;
            let x = div()
                .id(ElementId::Name(format!("{group}-remove").into()))
                .debug_selector({
                    let selector = format!("{selector}-remove");
                    move || selector
                })
                .size(px(button))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(remove_label.clone())
                .map(|el| {
                    if focused {
                        el
                    } else {
                        el.invisible().group_hover(group.clone(), |st| st.visible())
                    }
                })
                .on_click(remove)
                .child(sand::icon(
                    Icon::Close,
                    if phone { 15.0 } else { 10.0 },
                    p.ink(4).solid(),
                ));
            let key = // The key column gives way before the value does
                    // (r1206 FH): KEY_WIDTH while the row has room for both,
                    // down to `key_least` on a narrow slip.
                    div()
                        .id(ElementId::Name(format!("field-key-group-{}", row.n).into()))
                        .debug_selector({
                            let selector = format!("{selector}-key");
                            move || selector
                        })
                        .map(|el| {
                            if phone {
                                el.flex_1().min_w_0()
                            } else {
                                el.flex_basis(px(KEY_WIDTH))
                                    .flex_grow(0.0)
                                    .flex_shrink(GIVES_WAY_FIRST)
                                    .min_w(px(key_least))
                                    .pt(px(2.0))
                            }
                        })
                        .font_role(Role::Index)
                        .map(|el| {
                            if phone {
                                el.type_px(s.label, s.line_body)
                            } else {
                                el.type_px(KEY_TYPE, 18.0)
                            }
                        })
                        .text_color(p.ink(3).solid())
                        .when(matches!(self.owner, Owner::Module { .. }), |d| {
                            d.role(gpui::Role::Group)
                                .aria_label(t(cx, keys::kv_editor::KEY_PLACEHOLDER))
                        })
                        .child(row.key.clone());
            let value = div()
                .id(ElementId::Name(
                    format!("field-value-group-{}", row.n).into(),
                ))
                .debug_selector({
                    let selector = format!("{selector}-value");
                    move || selector
                })
                .map(|el| {
                    if phone {
                        el.w_full()
                    } else {
                        el.flex_basis(px(VALUE_ROOM))
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                    }
                })
                .min_w_0()
                .font_role(Role::Prose)
                .map(|el| {
                    if phone {
                        el.type_px(s.body, s.body * 1.6)
                    } else {
                        el.type_px(s.caption, s.caption * 1.6)
                    }
                })
                .text_color(p.ink(1).solid())
                .when(matches!(self.owner, Owner::Module { .. }), |d| {
                    d.role(gpui::Role::Group)
                        .aria_label(t(cx, keys::kv_editor::VALUE_PLACEHOLDER))
                })
                .child(row.value.clone())
                .children(kv_ul)
                .children(row.failed.then(|| t(cx, keys::k4_pages::SAVE_FAILED)))
                .children(row.failed.then(|| {
                    dr_ui::components::Button::new(
                        ElementId::Name(format!("retry-kv-{retry_n}").into()),
                        t(cx, keys::markdown_share::RETRY),
                    )
                    .on_click(cx.listener(move |v, _, window, cx| {
                        v.commit_module(retry_n, true, window, cx)
                    }))
                }));
            list = list.child(
                glass::glass_box(
                    ElementId::Name(group.clone()),
                    GlassKind::Rest,
                    Mode::default(),
                    focused,
                    Spec::new(Tone::Clear, 3.0),
                    window,
                    cx,
                )
                .group(group.clone())
                .on_action(move |_: &dr_shell::NewComment, window, cx| {
                    if let Some((entry, module, rid)) = &kv_action {
                        cx.stop_propagation();
                        if let Some(ws) = ws_action.upgrade() {
                            let entry = entry.clone();
                            let module = module.clone();
                            let rid = rid.clone();
                            let ret = focus_action.clone();
                            ws.update(cx, |ws, cx| {
                                ws.open_part_composer(
                                    &entry,
                                    &module,
                                    dr_workspace::dto::CommentPartDto::KvRow { row: rid },
                                    None,
                                    Some(ret),
                                    window,
                                    cx,
                                );
                            });
                        }
                    }
                })
                .debug_selector({
                    let selector = format!("{selector}-row");
                    move || selector
                })
                .pl(px(ROW_PAD_LEFT))
                .pr(px(ROW_PAD_RIGHT))
                .py(px(5.0))
                .rounded(px(3.0))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(ROW_GAP))
                .children(held)
                .map(|el| {
                    if phone {
                        el.flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .child(key)
                                    .children(comment_btn)
                                    .child(x),
                            )
                            .child(value)
                    } else {
                        el.child(key).child(value).children(comment_btn).child(x)
                    }
                }),
            );
        }
        let stops: Vec<_> = self
            .rows
            .iter()
            .flat_map(|row| [row.key.focus_handle(cx), row.value.focus_handle(cx)])
            .collect();
        let list = tab_through(div(), stops).flex().flex_col().child(list);
        page::column(look, ROW_ROOM, list).when(self.last, |el| el.pb(px(80.0)))
    }
}

impl Fields {
    /// 「新增字段」, drawn at the right of the module's title row
    /// ([`dr_shell::v3::Rendered::head_action`]).
    pub fn add_action(
        fields: WeakEntity<Fields>,
        window: &Window,
        cx: &gpui::App,
    ) -> gpui::AnyElement {
        page::text_action(
            "fields-add",
            t(cx, keys::kv_editor::ADD_FIELD),
            move |_, window, cx| {
                fields.update(cx, |f, cx| f.add_row(window, cx)).ok();
            },
            window,
            cx,
        )
    }
}

impl Drafts for Fields {
    fn drain(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Drain {
        for n in self.rows.iter().map(|r| r.n).collect::<Vec<_>>() {
            self.commit_module(n, false, window, cx);
        }
        if self.module_reading || self.rows.iter().any(|r| r.pending) {
            return Drain::Pending;
        }
        if self
            .rows
            .iter()
            .any(|r| r.failed || r.draft != r.stored || r.removing)
        {
            return Drain::Failed(t(cx, keys::k4_pages::SAVE_FAILED).to_string());
        }
        Drain::Ready
    }
}

#[cfg(test)]
impl Fields {
    pub(crate) fn release_test_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.first() {
            self.commit_module(row.n, true, window, cx);
        }
    }
}
