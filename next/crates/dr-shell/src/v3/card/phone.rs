//! The entry card a held finger brings up across a phone's foot: what the
//! entry is (its name, its summary, its fields and status), the three things
//! done to it most in one line, then every other row of the shared card
//! ([`super::rows`]).

use super::*;
use crate::workspace::phone::stand::Stand;
use dr_ui::{
    components::Segmented,
    fonts::weight,
    glass::{self, Kind, Mode, Spec, Tone},
    sand::KindMark,
    tokens::{radius, surface},
};

/// How far the card's words stand from its sides.
const PAD: f32 = 18.0;
/// How wide a field's name is, before its value.
const LABEL: f32 = 72.0;
/// How high each of the three buttons is.
const ACT: f32 = 46.0;
/// The row the review registers on every entry's card.
const WRITE_COMMENT: &str = "entry-write-comment";
/// The rows that leave for a page, which the paper then shows.
const TO_PAGE: [&str; 4] = [
    OPEN,
    WRITE_COMMENT,
    "entry-open-book",
    "entry-edit-template",
];

/// Runs a row of the card. One that goes to a page brings the paper back
/// over the panel the card was opened in; so does any other that leaves the
/// workspace on another page (a new entry).
fn act(run: RunRow, to_page: bool, host: &PageMenuHost) -> RunRow {
    let weak = host.workspace.clone();
    Rc::new(move |window, cx| {
        let Some(ws) = weak.upgrade() else { return };
        let before = ws.read(cx).nav.current().cloned();
        if to_page {
            ws.update(cx, |ws, cx| ws.stand_at(Stand::Paper, window, cx));
        }
        run(window, cx);
        if !to_page && ws.read(cx).nav.current() != before.as_ref() {
            ws.update(cx, |ws, cx| ws.stand_at(Stand::Paper, window, cx));
        }
    })
}

/// Opens the entry and, beside it, the Agent, which reads the page in front.
fn to_agent(target: &Target, host: &PageMenuHost) -> RunRow {
    let open = open(host, target.clone());
    let weak = host.workspace.clone();
    Rc::new(move |window, cx| {
        let Some(ws) = weak.upgrade() else { return };
        open(window, cx);
        ws.update(cx, |ws, cx| {
            ws.stand_at(Stand::Paper, window, cx);
            ws.reveal_companion(window, cx);
        });
    })
}

fn hairline(theme: &Theme) -> Div {
    div()
        .mx(px(PAD))
        .my(px(4.0))
        .h(px(surface::HAIRLINE))
        .bg(theme.palette.local_hairline())
}

/// A field and what it holds.
fn field(name: SharedString, value: AnyElement, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .px(px(PAD))
        .py(px(4.0))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.0))
        .font_role(Role::Ui)
        .child(
            div()
                .flex_none()
                .w(px(LABEL))
                .truncate()
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(3).solid())
                .child(name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid())
                .child(value),
        )
}

/// One of the three in a line.
fn button(
    id: SharedString,
    icon: Icon,
    label: SharedString,
    run: Option<RunRow>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let selector = id.to_string();
    glass::glass_box(
        id,
        Kind::Hidden,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, radius::MD),
        window,
        cx,
    )
    .debug_selector(move || selector)
    .flex_1()
    .min_w_0()
    .h(px(ACT))
    .rounded(px(radius::MD))
    .flex()
    .items_center()
    .justify_center()
    .gap(px(6.0))
    .role(gpui::Role::Button)
    .aria_label(label.clone())
    .when(run.is_none(), |el| el.opacity(0.4))
    .when_some(run, |el, run| {
        el.on_click(move |_, window, cx| run(window, cx))
    })
    .child(sand::icon(icon, 18.0, p.ink(2).solid()))
    .child(
        div()
            .min_w_0()
            .truncate()
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(1).solid())
            .child(label),
    )
    .into_any_element()
}

pub(super) fn body(
    id: &str,
    target: &Target,
    host: &PageMenuHost,
    extra: &CardRows,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let mut card = div()
        .id(SharedString::from(format!("{id}-body")))
        .debug_selector(|| "entry-card".into())
        .w_full()
        .min_w_0()
        .overflow_x_hidden()
        .pt(px(14.0))
        .pb(px(6.0))
        .flex()
        .flex_col();
    let (mark, color) = host.book.mark(target);
    let book = host.book.v3();
    let eid = match target {
        Target::Entry { id, .. } => id.as_str(),
        _ => "",
    };
    let known = book.filter(|v| v.entry(eid).is_some());
    let kind = known.map(|v| {
        let words = v.entry_words(eid);
        let below = v
            .levels
            .get(eid)
            .map_or(0, |level| level.children.len() + level.members.len());
        let count = if words > 0 {
            Some(tf(cx, keys::shell_ui::WORDS_SHORT, &[("count", &words)]))
        } else if below > 0 {
            Some(tf(cx, keys::v3_shell::ENTRY_COUNT, &[("count", &below)]))
        } else {
            None
        };
        v.template_of(eid)
            .map(|tpl| tpl.name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .into_iter()
            .chain(count.map(|c| c.to_string()))
            .collect::<Vec<_>>()
            .join(" · ")
    });
    card = card.child(
        div()
            .px(px(PAD))
            .pb(px(4.0))
            .flex()
            .flex_row()
            .items_baseline()
            .gap(px(8.0))
            .child({
                let mark = KindMark::new(SharedString::from(format!("{id}-mark")), mark);
                div().flex_none().self_center().child(match color {
                    Some(color) => mark.color(color),
                    None => mark,
                })
            })
            .child(
                div()
                    .debug_selector(|| "entry-card-title".into())
                    .flex_1()
                    .min_w_0()
                    .font_role(Role::Structure)
                    .weight(weight::MEDIUM)
                    .type_px(20.0, 28.0)
                    .text_color(p.ink(1).solid())
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(host.book.title(target).unwrap_or_default().to_owned()),
            )
            .children(kind.filter(|kind| !kind.is_empty()).map(|kind| {
                div()
                    .flex_none()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .child(kind)
            })),
    );
    let all = rows(target, host, extra, cx);
    if let Some(v) = known {
        if let Some(summary) = v.entry_summary(eid) {
            card = card.child(
                div()
                    .px(px(PAD))
                    .pt(px(2.0))
                    .pb(px(4.0))
                    .font_role(Role::Prose)
                    .type_px(s.body, 26.0)
                    .text_color(p.ink(2).solid())
                    .line_clamp(5)
                    .text_ellipsis()
                    .child(dr_ui::text::wrapped(summary.to_owned())),
            );
        }
        let aliases = v.entry_aliases(eid);
        if !aliases.is_empty() {
            card = card.child(
                div()
                    .px(px(PAD))
                    .pb(px(2.0))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .truncate()
                    .child(aliases.join(" / ")),
            );
        }
        for (name, value) in preview_rows(v, eid, PREVIEW_ROWS) {
            let value = match value {
                PreviewVal::Text(text) => div()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(dr_ui::text::wrapped(text))
                    .into_any_element(),
                PreviewVal::Bool(true) => div()
                    .h(px(s.line_body))
                    .flex()
                    .items_center()
                    .child(sand::icon(Icon::Check, 16.0, p.ink(1).solid()))
                    .into_any_element(),
                PreviewVal::Bool(false) => div()
                    .text_color(p.ink(4).solid())
                    .child("—")
                    .into_any_element(),
            };
            card = card.child(field(name.into(), value, &theme));
        }
        // What it hangs on, by name.
        let hosts: Vec<&str> = v
            .levels
            .iter()
            .filter(|(_, level)| level.members.iter().any(|m| m == eid))
            .filter_map(|(on, _)| v.entry(on))
            .map(|e| e.title.as_str())
            .collect();
        if !hosts.is_empty() {
            card = card.child(field(
                t(cx, keys::v5_fill::HANGS_ON),
                div()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(hosts.join(" · "))
                    .into_any_element(),
                &theme,
            ));
        }
    }
    // The status's values in one line under its name, the one held pressed.
    let choices: Vec<&Row> = all.iter().filter(|r| r.choice.is_some()).collect();
    if let Some(name) = choices.first().and_then(|r| r.choice.clone()) {
        let held = choices.iter().position(|r| r.checked).unwrap_or(usize::MAX);
        let runs: Vec<Option<RunRow>> = choices.iter().map(|r| r.run.clone()).collect();
        let values = Segmented::new(
            SharedString::from(format!("{id}-choice")),
            choices.iter().map(|r| r.label.clone()),
            held,
        )
        .on_change(move |index, window, cx| {
            if let Some(Some(run)) = runs.get(index) {
                run(window, cx);
            }
        });
        card = card.child(
            div()
                .debug_selector(|| "entry-card-choice".into())
                .pl(px(PAD))
                .py(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_none()
                        .w(px(LABEL))
                        .truncate()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(3).solid())
                        .child(name),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-choice-strip")))
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        // From under the first value's own padding, so its
                        // words begin where the other fields' do.
                        .ml(px(-10.0))
                        .child(values),
                ),
        );
    }
    let find = |row: &str| {
        all.iter()
            .find(|r| r.id.as_ref() == row)
            .and_then(|r| r.run.clone())
            .map(|run| act(run, true, host))
    };
    card = card.child(hairline(&theme)).child(
        div()
            .px(px(8.0))
            .flex()
            .flex_row()
            .child(button(
                "entry-card-open".into(),
                Icon::OpenBook,
                t(cx, keys::v3_shell::OPEN),
                find(OPEN),
                window,
                cx,
            ))
            .child(button(
                "entry-card-comment".into(),
                Icon::Comment,
                t(cx, keys::v3_review::COMMENT_BUTTON),
                find(WRITE_COMMENT),
                window,
                cx,
            ))
            .child(button(
                "entry-card-agent".into(),
                Icon::Shikigami,
                t(cx, keys::v3_review::HAND_TO_AGENT),
                known.map(|_| to_agent(target, host)),
                window,
                cx,
            )),
    );
    let more: Vec<&Row> = all
        .iter()
        .filter(|r| r.choice.is_none() && !matches!(r.id.as_ref(), OPEN | WRITE_COMMENT))
        .collect();
    for danger in [false, true] {
        let mut section = div().flex().flex_col();
        let mut any = false;
        for row in more.iter().filter(|r| r.danger == danger) {
            any = true;
            let run = row
                .run
                .clone()
                .map(|run| act(run, TO_PAGE.contains(&row.id.as_ref()), host));
            let shown = Row {
                id: row.id.clone(),
                label: row.label.clone(),
                icon: row.icon,
                danger: row.danger,
                checked: row.checked,
                run,
                choice: None,
            };
            section = section.child(render_card_action(id, &shown, None));
        }
        if any {
            card = card.child(hairline(&theme)).child(section);
        }
    }
    card.into_any_element()
}
