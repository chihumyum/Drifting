//! 账号 under a finger (the phone prototype's `acc` and `prof`): who is
//! signed in, 托管同步 and the storage, then a line for each thing the
//! account does. The profile and a new password are pages of their own over
//! the settings.

use dr_shell::settings::panel::{UNDER_GAP, beside_or_under};
use dr_ui::{components::paper, form, touch};
use gpui::StatefulInteractiveElement as _;

use super::*;

/// A line of the account's slip.
const ROW: f32 = 54.0;
/// Between what a line says and what stands at its end.
const LINE_GAP: f32 = 12.0;

/// What the lines open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opens {
    Profile,
    Password,
}

impl AccountSettingsView {
    pub(super) fn on_phone(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::settings::hosted as h;
        let (state, _, signing_out) = shown_account_state(cx);
        let slip = div().id("settings-account-hosted").flex().flex_col();
        if !state.status.has_account() {
            return slip
                .child(note(t(cx, h::DESCRIPTION), theme).pt(px(12.0)).pb(px(4.0)))
                .child(
                    // Two short things: the button goes under the name where
                    // the two do not fit on one line (German).
                    line(theme)
                        .flex_wrap()
                        .gap_y(px(UNDER_GAP))
                        .child(name(t(cx, h::NO_ACCOUNT), theme).flex_auto())
                        .when(state.hosted_configured, |el| {
                            el.child(
                                Button::new("settings-account-signin", t(cx, h::SIGN_IN))
                                    .primary()
                                    .on_click(|_, window, cx| open_auth_dialog(window, cx)),
                            )
                        }),
                )
                .into_any_element();
        }
        self.refresh_usage_if_needed(cx);
        let connected = state.status == SessionStatus::Connected;
        let who = self.who(connected, theme, window, cx);
        let sync = self.sync_lines(connected, theme, cx);
        let mut slip = slip.child(who).children(sync);
        if state.status == SessionStatus::NeedsReauth {
            slip = slip.child(
                press_line(
                    "settings-account-signin",
                    t(cx, h::SIGN_IN),
                    theme.palette.accent.solid(),
                    false,
                    theme,
                )
                .on_click(|_, window, cx| open_auth_dialog(window, cx)),
            );
        }
        if connected {
            let entity = cx.entity();
            slip = slip.child(
                press_line(
                    "account-password",
                    t(cx, h::CHANGE_PASSWORD),
                    theme.palette.ink(1).solid(),
                    true,
                    theme,
                )
                .on_click(move |_, window, cx| open(Opens::Password, &entity, window, cx)),
            );
        }
        if connected && !self.shares.is_empty() {
            let entity = cx.entity();
            slip = slip.child(
                press_line(
                    "account-shares",
                    t(cx, keys::shared_links::TITLE),
                    theme.palette.ink(1).solid(),
                    true,
                    theme,
                )
                .on_click(move |_, window, cx| {
                    entity.update(cx, |v, cx| v.open_shares(window, cx))
                }),
            );
        }
        slip.child(
            press_line(
                "account-sync-disconnect",
                t(cx, h::DISCONNECT),
                theme.palette.ink(1).solid(),
                false,
                theme,
            )
            .when(!signing_out, |el| {
                el.on_click(|_, window, cx| open_disconnect_sync_dialog(window, cx))
            }),
        )
        .child(
            press_line(
                "settings-account-signout",
                t(cx, if signing_out { h::WORKING } else { h::SIGN_OUT }),
                theme.palette.danger.solid(),
                false,
                theme,
            )
            .when(!signing_out, |el| {
                el.on_click(|_, window, cx| request_sign_out(window, cx))
            }),
        )
        .when(standing(&state, cx) == SessionStatus::Connected, |slip| {
            slip.child(
                press_line(
                    "account-delete",
                    t(cx, keys::auth::deletion::OPEN),
                    theme.palette.ink(1).solid(),
                    true,
                    theme,
                )
                .when(!signing_out, |el| {
                    el.on_click(|_, window, cx| open_deletion(window, cx))
                }),
            )
        })
        .into_any_element()
    }

    /// Who is signed in; a press opens the profile.
    fn who(
        &self,
        connected: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::settings::hosted::session as sess;
        let (p, s) = (theme.palette, theme.scale);
        let (state, _, _) = shown_account_state(cx);
        let entity = cx.entity();
        let mail = state.user.as_ref().map(|u| u.email.clone());
        let standing = match standing(&state, cx) {
            SessionStatus::Connected => None,
            SessionStatus::Checking => Some(sess::CHECKING),
            SessionStatus::Offline => Some(sess::OFFLINE),
            SessionStatus::NeedsReauth => Some(sess::NEEDS_REAUTH),
            SessionStatus::SignedOut => Some(sess::SIGNED_OUT),
        };
        div()
            .id("account-who")
            .debug_selector(|| "account-who".into())
            .py(px(12.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .when(connected, |el| {
                el.role(gpui::Role::Button)
                    .aria_label(t(cx, keys::settings::hosted::PROFILE_TITLE))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| open(Opens::Profile, &entity, window, cx))
            })
            .child(dr_shell::account::avatar(46.0, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_role(Role::Structure)
                            .weight(dr_ui::fonts::weight::MEDIUM)
                            .type_px(theme.scale.title - 2.0, theme.scale.line_title - 2.0)
                            .text_color(p.ink(1).solid())
                            .child(dr_shell::account::display_name(cx)),
                    )
                    .children(
                        mail.into_iter()
                            .map(SharedString::from)
                            .chain(standing.map(|key| t(cx, key)))
                            .map(|text| {
                                div()
                                    .truncate()
                                    .font_role(Role::Ui)
                                    .type_px(s.caption + 1.0, s.line_caption + 2.0)
                                    .text_color(p.muted().solid())
                                    .child(text)
                            }),
                    ),
            )
            .when(connected, |el| {
                el.child(sand::icon(Icon::ChevronRight, 14.0, p.muted().solid()))
            })
            .into_any_element()
    }

    /// 托管同步: how it stands, how far the books have come down, the
    /// storage.
    fn sync_lines(
        &self,
        connected: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use keys::settings::hosted as h;
        let p = theme.palette;
        let st = dr_shell::sync::status(cx);
        let headline = sync_headline(&st, cx);
        let mut said = div().flex().flex_col().child(
            name(headline, theme).when(st.quota_blocked || st.init_failed, |el| {
                el.text_color(p.danger.solid())
            }),
        );
        if let Some(at) = st.last_sync_ok_ms {
            said = said.child(note(
                tf(cx, h::LAST_SYNCED, &[("time", &synced_ago(at, cx))]),
                theme,
            ));
        }
        let paused = st.paused;
        let mut lines = vec![
            heading(t(cx, h::SYNC_TITLE), theme),
            line(theme)
                .child(beside_or_under(
                    said,
                    Button::new(
                        "account-sync-pause",
                        t(cx, if paused { h::RESUME } else { h::PAUSE }),
                    )
                    .disabled(!connected)
                    .on_click(move |_, _, cx| dr_shell::sync::set_paused(!paused, cx)),
                    LINE_GAP,
                ))
                .into_any_element(),
        ];
        if let Some(progress) = st.restore {
            lines.push(
                div()
                    .id("account-sync-restore")
                    .debug_selector(|| "account-sync-restore".into())
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        sand::Readout::new("account-sync-restore-progress", progress.ratio())
                            .color(p.accent),
                    )
                    .child(note(progress.line(cx), theme))
                    .into_any_element(),
            );
        }
        let still = st.syncing || !connected;
        lines.push(
            press_line(
                "account-sync-now",
                t(cx, h::SYNC_NOW),
                if still {
                    p.muted().solid()
                } else {
                    p.ink(1).solid()
                },
                false,
                theme,
            )
            .child(sand::icon(Icon::Rotate, 16.0, p.muted().solid()))
            .when(!still, |el| el.on_click(|_, _, cx| crate::sync_now(cx)))
            .into_any_element(),
        );
        if let Some(usage) = self.sync_usage {
            let quota = usage.quota_bytes.max(1);
            let share = (usage.used_bytes as f32 / quota as f32).clamp(0.0, 1.0);
            let said = tf(
                cx,
                h::STORAGE_DESCRIPTION,
                &[
                    ("used", &format_bytes(usage.used_bytes)),
                    ("quota", &format_bytes(usage.quota_bytes)),
                ],
            );
            lines.push(heading(t(cx, h::STORAGE), theme));
            lines.push(
                div()
                    .pt(px(4.0))
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(note(said, theme))
                    .child(
                        sand::Readout::new("account-sync-quota", share).color(if share > 0.9 {
                            p.danger
                        } else {
                            p.accent
                        }),
                    )
                    .into_any_element(),
            );
        }
        lines
    }
}

/// A line of the slip, ruled off from the one above it.
fn line(theme: &Theme) -> gpui::Div {
    let p = theme.palette;
    div()
        .min_h(px(ROW))
        .py(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(LINE_GAP))
        .border_t(px(surface::HAIRLINE))
        .border_color(p.subtle_hairline())
}

fn name(text: SharedString, theme: &Theme) -> gpui::Div {
    let s = theme.scale;
    div()
        .font_role(Role::Ui)
        .type_px(s.menu_text, s.menu_line)
        .text_color(theme.palette.ink(1).solid())
        .child(dr_ui::text::wrapped(text))
}

fn note(text: SharedString, theme: &Theme) -> gpui::Div {
    let s = theme.scale;
    div()
        .font_role(Role::Ui)
        .type_px(s.caption + 1.0, s.line_caption + 2.0)
        .text_color(theme.palette.muted().solid())
        .child(dr_ui::text::wrapped(text))
}

fn heading(text: SharedString, theme: &Theme) -> AnyElement {
    paper::label(text, theme)
        .pt(px(20.0))
        .pb(px(8.0))
        .into_any_element()
}

/// A line that does something wherever it is pressed.
fn press_line(
    id: &'static str,
    label: SharedString,
    color: gpui::Hsla,
    opens: bool,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    line(theme)
        .id(id)
        .debug_selector(move || id.into())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .cursor_pointer()
        .child(name(label, theme).text_color(color).flex_1().min_w_0())
        .when(opens, |el| {
            el.child(sand::icon(
                Icon::ChevronRight,
                14.0,
                theme.palette.muted().solid(),
            ))
        })
}

/// Opens `what` over the settings.
fn open(what: Opens, view: &Entity<AccountSettingsView>, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let account = view.clone();
    let page = cx.new(|cx| AccountPage {
        what,
        _watch: cx.observe(&account, |_, _, cx| cx.notify()),
        account,
        sight: form::Sight::default(),
    });
    dr_shell::dialogs::show_in(handle, cx, page.into());
}

/// The profile, or a new password: the account's own fields on a page.
struct AccountPage {
    what: Opens,
    account: Entity<AccountSettingsView>,
    sight: form::Sight,
    _watch: Subscription,
}

impl AccountPage {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.blur(cx);
        // What was typed of a password goes with its page.
        if self.what == Opens::Password {
            self.account.update(cx, |v, cx| {
                for field in [&v.current_password, &v.new_password, &v.confirm_password] {
                    field.update(cx, |f, cx| f.set_text("", cx));
                }
            });
        }
        let id = cx.entity_id();
        cx.defer(move |cx| dr_shell::dialogs::hide(cx, id));
    }
}

impl Render for AccountPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use keys::settings::hosted as h;
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let account = self.account.clone();
        let (inputs, busy, saved, failed) = {
            let v = account.read(cx);
            match self.what {
                Opens::Profile => (
                    vec![(h::DISPLAY_NAME, v.display_name.clone())],
                    v.profile_busy,
                    v.profile_saved.then(|| t(cx, h::PROFILE_SAVED)),
                    v.profile_error.clone(),
                ),
                Opens::Password => (
                    vec![
                        (h::CURRENT_PASSWORD, v.current_password.clone()),
                        (h::NEW_PASSWORD, v.new_password.clone()),
                        (h::CONFIRM_PASSWORD, v.confirm_password.clone()),
                    ],
                    v.password_busy,
                    v.password_saved.then(|| t(cx, h::PASSWORD_SAVED)),
                    v.password_error.clone(),
                ),
            }
        };
        let focused = inputs
            .iter()
            .position(|(_, f)| f.read(cx).focus_handle(cx).is_focused(window));
        self.sight.keep(focused, cx);
        let mut fields: Vec<AnyElement> = inputs
            .into_iter()
            .map(|(label, field)| form::field(t(cx, label), field, &theme).into_any_element())
            .collect();
        if self.what == Opens::Profile {
            fields.push(picture(&account, busy, &theme, window, cx));
        } else {
            fields.push(form::line(t(cx, h::PASSWORD_SESSIONS), &theme).into_any_element());
        }
        let said = match (failed, saved) {
            (Some(err), _) => Some(form::said(err, p.danger.solid(), &theme)),
            (None, Some(done)) => Some(form::said(done, p.ink(2).solid(), &theme)),
            _ => None,
        };
        let (id, title, save, label) = match self.what {
            Opens::Profile => (
                "account-page-profile",
                h::PROFILE_TITLE,
                "account-save-profile",
                h::SAVE_PROFILE,
            ),
            Opens::Password => (
                "account-page-password",
                h::CHANGE_PASSWORD,
                "account-change-password",
                h::CHANGE_PASSWORD,
            ),
        };
        let what = self.what;
        let foot = div().children(said).child(
            Button::new(save, t(cx, label))
                .primary()
                .wide()
                .disabled(busy)
                .busy(busy)
                .on_click(move |_, _, cx| {
                    account.update(cx, |v, cx| match what {
                        Opens::Profile => v.save_name(cx),
                        Opens::Password => v.submit_password(cx),
                    })
                }),
        );
        let body = form::body("account-page-fields", &self.sight.scroll, fields, foot, cx);
        let page = cx.entity();
        touch::Page::new(
            id,
            t(cx, title),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| page.update(cx, |d, cx| d.close(window, cx)),
        )
        .render(body, window, cx)
    }
}

/// The account's picture, and another one for it.
fn picture(
    account: &Entity<AccountSettingsView>,
    busy: bool,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use keys::settings::hosted as h;
    let has = shown_account_state(cx)
        .0
        .user
        .is_some_and(|u| u.image.is_some());
    let (choose, remove) = (account.clone(), account.clone());
    let buttons = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(12.0))
        .child(dr_shell::account::avatar(46.0, window, cx))
        .child(
            Button::new("account-choose-avatar", t(cx, h::CHOOSE_AVATAR))
                .disabled(busy)
                .on_click(move |_, window, cx| {
                    choose.update(cx, |v, cx| v.choose_avatar(window, cx))
                }),
        )
        .when(has, |el| {
            el.child(
                Button::new("account-remove-avatar", t(cx, h::REMOVE_AVATAR))
                    .text()
                    .disabled(busy)
                    .on_click(move |_, _, cx| remove.update(cx, |v, cx| v.remove_avatar(cx))),
            )
        });
    form::field(t(cx, h::AVATAR), buttons, theme).into_any_element()
}
