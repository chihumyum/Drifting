//! The row over a phone's keyboard, in the foot row's place while the author
//! writes or a finger holds words selected (docs/rust-rewrite/phone.md).
//!
//! With the caret in the text: 格式, 撤销, 批注, 交给 Agent; 沉浸写作 and
//! 收起键盘 at the right. With words selected: 格式, and × at the right; the
//! rest is in the system's own menu over the words ([`dr_ui::text_menu`]),
//! and where it has none, here: 拷贝, 批注, 交给 Agent. 格式 turns the row
//! into the formats, and back. What they do is the editor's own
//! ([`dr_editor::assist::phone`]); the desktop's floating bar has the same.

use std::time::Duration;

use dr_editor::assist::{Assist, phone::Keys};
use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::menu::{float_shadow, slab_edge},
    fonts::Role,
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    touch,
};
use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
    div, prelude::FluentBuilder as _, px,
};

use super::Workspace;
use crate::actions::ToggleImmersiveWriting;
use crate::strings::t;

/// The row, its room at the window's sides and under it, and a button in it.
const HEIGHT: f32 = 48.0;
const INSET: f32 = 8.0;
const BUTTON: f32 = 44.0;
const BUTTON_MIN: f32 = 42.0;
const GLYPH: f32 = 22.0;

/// How far the row stands from the window's foot: on the keyboard's top
/// edge, or, with none on screen, clear of what the system keeps there.
pub fn row_bottom(foot: f32, keyboard: f32) -> f32 {
    if keyboard > 0.0 {
        keyboard + INSET
    } else {
        foot.max(INSET)
    }
}

impl Workspace {
    /// The text in front whose words a finger holds selected, or which has
    /// the keyboard; with what its row is for.
    fn phone_writer(&self, window: &Window, cx: &App) -> Option<(Entity<Assist>, Keys)> {
        if self.composer.is_some() {
            return None;
        }
        self.front_assists(cx).into_iter().find_map(|assist| {
            let keys = assist.read(cx).keys(window, cx)?;
            Some((assist, keys))
        })
    }

    /// The page in front has words a finger holds selected (the keyboard may
    /// be away).
    pub(super) fn phone_selecting(&self, cx: &App) -> bool {
        self.composer.is_none()
            && self
                .front_assists(cx)
                .iter()
                .any(|assist| assist.read(cx).holds_selection(cx))
    }

    /// Lets those words go, as the row's × does; whether there were any.
    pub(super) fn let_words_go(&self, cx: &mut Context<Self>) -> bool {
        let assists = self.front_assists(cx);
        let holding = assists
            .iter()
            .find(|assist| assist.read(cx).holds_selection(cx));
        if let Some(assist) = holding {
            let prose = assist.read(cx).prose().clone();
            prose.update(cx, |e, cx| e.drop_selection(cx));
        }
        holding.is_some()
    }

    fn front_assists(&self, cx: &App) -> Vec<Entity<Assist>> {
        let Some(target) = self.nav.active_tab().map(|t| t.focused().target.clone()) else {
            return Vec::new();
        };
        self.editors
            .get(&target.key())
            .map(|page| page.views().into_iter().map(|v| v.assist(cx)).collect())
            .unwrap_or_default()
    }

    /// Opens 「Agent」 with `words` put before what its composer holds.
    /// Nothing is sent.
    pub fn give_agent_words(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_companion(window, cx);
        let panel =
            super::sidebar::companion_panel(self, crate::panes::PaneId::Primary, window, cx);
        if let (Some(panel), Some(take)) = (panel, crate::pages::agent_words(cx)) {
            take(&panel.body, words, cx);
        }
    }
}

/// Puts the keyboard away: the text is only read again.
fn put_keyboard_away(window: &mut Window, cx: &mut App) {
    window.blur(cx);
    window.dismiss_virtual_keyboard();
}

/// How long the keyboard may be gone while it passes from one text to the
/// next: a card's field takes the focus a frame after the text let it go.
const PASSING: Duration = Duration::from_millis(150);
/// How long it may take to come back with the app, or from under one of the
/// system's sheets.
const RETURNING: Duration = Duration::from_millis(400);

/// The keyboard went, and nobody asked the text to let go: GPUI puts it away
/// under a finger that comes down over it, and so may the system. The page's
/// text or the field that had it would keep the focus and its caret blink.
/// Gone for good, it is only read again.
///
/// While the author is elsewhere (another app, the system's sheet choosing
/// a file) the caret waits: the keyboard comes back with them.
pub(super) fn keyboard_gone(window: &Window, cx: &mut Context<Workspace>) -> Task<()> {
    cx.spawn_in(window, async move |ws, cx| {
        let mut wait = PASSING;
        let mut were_elsewhere = false;
        loop {
            cx.background_executor().timer(wait).await;
            let done = ws.update_in(cx, |ws, window, cx| {
                let elsewhere = !window.is_window_active() || dr_ui::files::sheet_up(cx);
                if ws.keyboard_up() {
                    return true;
                }
                // Just back: the keyboard is still on its way.
                if elsewhere || std::mem::take(&mut were_elsewhere) {
                    were_elsewhere = elsewhere;
                    return false;
                }
                if typed_into(window, cx) {
                    put_keyboard_away(window, cx);
                }
                true
            });
            if done.unwrap_or(true) {
                return;
            }
            wait = RETURNING;
        }
    })
}

/// Whether what has the focus takes text: the prose, or a field. (A menu's
/// or a page's own focus stays.)
fn typed_into(window: &Window, cx: &App) -> bool {
    window.is_action_available(&gpui_prose::input::actions::Backspace, cx)
        || window.is_action_available(&dr_ui::input::field::Backspace, cx)
}

/// How far over the window's foot the row reaches.
pub(super) fn top(foot: f32, keyboard: f32) -> f32 {
    row_bottom(foot, keyboard) + HEIGHT
}

/// The row, if a text wants it. `(foot, keyboard)` is what the system and the
/// keyboard take of the window's foot.
pub(super) fn row(
    ws: &mut Workspace,
    (foot, keyboard): (f32, f32),
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (assist, keys) = ws.phone_writer(window, cx)?;
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let bottom = row_bottom(foot, keyboard);
    // The caret stays clear of the row and what it stands on.
    let (head, foot) = (px(touch::head(cx)), px(top(foot, keyboard)));
    let prose = assist.read(cx).prose().clone();
    prose.update(cx, |e, cx| e.set_covered(head, foot, window, cx));

    let buttons = match keys {
        Keys::Writing => writing(&assist, window, cx),
        Keys::Selected => selected(&assist, window, cx),
        Keys::Formats => formats(&assist, window, cx),
    };
    let surface = glass::surface(
        Ground::flat(p.desk),
        div()
            .id("phone-keys")
            .debug_selector(|| "phone-keys".into())
            .absolute()
            .left(px(INSET))
            .right(px(INSET))
            .bottom(px(bottom))
            .h(px(HEIGHT))
            .px(px(5.0))
            .rounded(px(HEIGHT / 2.0))
            .shadow(float_shadow(p))
            // The text keeps the keyboard while its row is pressed.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .flex()
            .flex_row()
            .items_center()
            .child(slab_edge(p, HEIGHT / 2.0))
            // A page still coasting under it does not take its taps.
            .child(touch::fixed())
            .children(buttons),
    );
    Some(surface.into_any_element())
}

/// The foot row is back in the row's place: only what the system keeps there
/// covers the text. The next keyboard then covers more than this one, and
/// the caret comes out from under it.
pub(super) fn cleared(foot: f32, ws: &Workspace, window: &Window, cx: &mut Context<Workspace>) {
    let (head, foot) = (px(touch::head(cx)), px(foot));
    for assist in ws.front_assists(cx) {
        let prose = assist.read(cx).prose().clone();
        prose.update(cx, |e, cx| e.set_covered(head, foot, window, cx));
    }
}

type Buttons = Vec<AnyElement>;

fn writing(assist: &Entity<Assist>, window: &mut Window, cx: &mut Context<Workspace>) -> Buttons {
    vec![
        format_button(assist, window, cx),
        icon_button(
            "phone-keys-undo",
            Icon::Rotate,
            t(cx, keys::shell_ui::MENU_UNDO),
            false,
            |window, cx| {
                window.dispatch_action(Box::new(gpui_prose::input::actions::Undo), cx);
            },
            window,
            cx,
        ),
        {
            let label = t(cx, keys::v3_review::COMMENT_BUTTON);
            let press = comment(assist, cx);
            icon_button(
                "phone-keys-comment",
                Icon::CommentPlus,
                label,
                false,
                press,
                window,
                cx,
            )
        },
        {
            let label = t(cx, keys::v3_review::HAND_TO_AGENT);
            let press = hand_over(assist, cx);
            icon_button(
                "phone-keys-agent",
                Icon::Shikigami,
                label,
                false,
                press,
                window,
                cx,
            )
        },
        div().flex_1().into_any_element(),
        icon_button(
            "phone-keys-immerse",
            Icon::Incense,
            t(cx, keys::immersive_writing::ENTER),
            false,
            |window, cx| window.dispatch_action(Box::new(ToggleImmersiveWriting), cx),
            window,
            cx,
        ),
        icon_button(
            "phone-keys-hide",
            Icon::ChevronDown,
            t(cx, keys::phone::HIDE_KEYBOARD),
            false,
            put_keyboard_away,
            window,
            cx,
        ),
    ]
}

fn selected(assist: &Entity<Assist>, window: &mut Window, cx: &mut Context<Workspace>) -> Buttons {
    let theme = Theme::of(window, cx);
    let clear = assist.clone();
    let mut row = Vec::new();
    if dr_ui::text_menu::has(cx) {
        row.push(format_button(assist, window, cx));
        row.push(div().flex_1().into_any_element());
    } else {
        let copy = assist.clone();
        row.extend([
            word_button(
                "phone-keys-copy",
                t(cx, keys::shell_ui::MENU_COPY),
                &theme,
                move |window, cx| copy.update(cx, |a, cx| a.copy_selection(window, cx)),
            ),
            word_button(
                "phone-keys-comment",
                t(cx, keys::v3_review::COMMENT_BUTTON),
                &theme,
                comment(assist, cx),
            ),
            word_button(
                "phone-keys-agent",
                t(cx, keys::v3_review::HAND_TO_AGENT),
                &theme,
                hand_over(assist, cx),
            ),
            div().flex_1().into_any_element(),
            format_button(assist, window, cx),
        ]);
    }
    row.push(icon_button(
        "phone-keys-clear",
        Icon::Close,
        t(cx, keys::common::CLOSE),
        false,
        move |_, cx| {
            clear.update(cx, |a, cx| {
                a.prose().clone().update(cx, |e, cx| e.drop_selection(cx))
            })
        },
        window,
        cx,
    ));
    row
}

fn formats(assist: &Entity<Assist>, window: &mut Window, cx: &mut Context<Workspace>) -> Buttons {
    let back = assist.clone();
    let mut row = vec![icon_button(
        "phone-keys-back",
        Icon::ChevronLeft,
        t(cx, keys::shell_ui::BACK_PLAIN),
        false,
        move |window, cx| {
            back.update(cx, |a, cx| a.show_formats(false, cx));
            window.refresh();
        },
        window,
        cx,
    )];
    let formats = assist.update(cx, |a, cx| a.format_keys(cx));
    for (ix, key) in formats.into_iter().enumerate() {
        let assist = assist.clone();
        let format = key.format;
        row.push(icon_button(
            ("phone-keys-format", ix),
            key.icon,
            key.label,
            key.on,
            move |window, cx| assist.update(cx, |a, cx| a.apply_format(format, window, cx)),
            window,
            cx,
        ));
    }
    row
}

fn format_button(
    assist: &Entity<Assist>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let assist = assist.clone();
    icon_button(
        "phone-keys-formats",
        Icon::FmtParagraph,
        t(cx, keys::phone::FORMAT),
        false,
        move |window, cx| {
            assist.update(cx, |a, cx| a.show_formats(true, cx));
            window.refresh();
        },
        window,
        cx,
    )
}

/// 批注: on the words selected, or on the entry the caret is in.
fn comment(
    assist: &Entity<Assist>,
    cx: &mut Context<Workspace>,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let (assist, ws) = (assist.clone(), cx.weak_entity());
    move |window, cx| {
        if assist.update(cx, |a, cx| a.comment_selection(cx)) {
            return;
        }
        let Some(entry) = assist.read(cx).entry(cx) else {
            return;
        };
        ws.update(cx, |ws, cx| {
            ws.open_entry_composer(&entry, None, None, window, cx)
        })
        .ok();
    }
}

/// 交给 Agent: its panel, the words selected quoted in its composer.
fn hand_over(
    assist: &Entity<Assist>,
    cx: &mut Context<Workspace>,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let (assist, ws) = (assist.clone(), cx.weak_entity());
    move |window, cx| {
        let words = assist.read(cx).selected_words(cx);
        assist.update(cx, |a, cx| {
            a.prose().clone().update(cx, |e, cx| e.drop_selection(cx))
        });
        put_keyboard_away(window, cx);
        ws.update(cx, |ws, cx| match words {
            Some(words) => ws.give_agent_words(format!("「{words}」\n"), window, cx),
            None => ws.reveal_companion(window, cx),
        })
        .ok();
    }
}

fn icon_button(
    id: impl Into<gpui::ElementId>,
    icon: Icon,
    label: SharedString,
    on: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let id: gpui::ElementId = id.into();
    let selector = id.to_string();
    glass::glass_box(
        id,
        Kind::Hidden,
        Mode::default(),
        on,
        Spec::new(Tone::Clear, BUTTON / 2.0),
        window,
        cx,
    )
    .debug_selector(move || selector)
    .h(px(BUTTON))
    .min_w(px(BUTTON_MIN))
    .rounded(px(BUTTON / 2.0))
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(label)
    .when(on, |el| el.aria_selected(true))
    .on_click(move |_, window, cx| press(window, cx))
    .child(sand::icon(icon, GLYPH, p.ink(1).solid()))
    .into_any_element()
}

fn word_button(
    id: &'static str,
    label: SharedString,
    theme: &Theme,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(BUTTON))
        .min_w(px(BUTTON_MIN))
        .px(px(9.0))
        .rounded(px(BUTTON / 2.0))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .active(|el| el.bg(p.wash_hover()))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .font_role(Role::Ui)
        .type_px(s.label, 22.0)
        .text_color(p.ink(1).solid())
        .on_click(move |_, window, cx| press(window, cx))
        .child(label)
        .into_any_element()
}

/// What a linked name's card asks for on a phone, of the workspace in its
/// window.
pub(super) fn register(cx: &mut App) {
    let workspace = |window: &Window| window.root::<Workspace>().flatten();
    dr_editor::assist::phone::set_host(
        cx,
        move |entry, window, cx| {
            if let Some(ws) = workspace(window) {
                ws.update(cx, |ws, cx| {
                    ws.open_entry_composer(entry, None, None, window, cx)
                });
            }
        },
        move |name, window, cx| {
            if let Some(ws) = workspace(window) {
                let words = format!("「{name}」\n");
                ws.update(cx, |ws, cx| ws.give_agent_words(words, window, cx));
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_stands_on_the_keyboard_or_clear_of_the_home_indicator() {
        assert_eq!(row_bottom(34.0, 300.0), 308.0);
        assert_eq!(row_bottom(34.0, 0.0), 34.0);
        // No indicator: never against the window's edge.
        assert_eq!(row_bottom(0.0, 0.0), 8.0);
    }
}
