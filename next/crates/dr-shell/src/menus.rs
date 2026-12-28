//! The menu bar (from spike P0-A).
//!
//! On macOS the Edit menu is load-bearing: AppKit routes ⌘X/⌘C/⌘V/⌘A through
//! the `cut:`/`copy:`/`paste:`/`selectAll:` items, adds Emoji & Symbols and
//! Dictation to it, and input methods look for it. GPUI turns each item back
//! into the action named here, so a view that handles the action makes the
//! item available.
//!
//! The menus stay in English this round: GPUI makes the menu titled exactly
//! `Window` the macOS Window menu, so a translated title loses the window
//! list (p0-a-skeleton.md, pitfall 6). See f6-shell.md, 「待协调」.
//!
//! On macOS there is a View menu with Enter Full Screen (⌃⌘F), as the 0.1
//! client's default Tauri menu had (2026-12-17). Its title and item stay in
//! English like `Window`. [`install`] hands the item to AppKit
//! (`toggleFullScreen:`), so AppKit adds no second one of its own and
//! retitles it Exit Full Screen in full screen; the key still reaches
//! [`ToggleFullScreen`] through the keymap first.
//!
//! Windows has no menu bar: GPUI keeps the menus as data and the key bindings
//! still work. It has no View menu.

use dr_i18n::{Key, keys};
use gpui::{App, Menu, MenuItem, OsAction, SystemMenuType};

use crate::ShellInfo;
use crate::actions::{
    About, BringAllToFront, CloseWindow, Copy, Cut, Hide, HideOthers, Minimize, OpenSettings,
    Paste, Quit, Redo, SelectAll, ShowAll, ToggleFullScreen, Undo, Zoom,
};

/// See the module comment.
pub const WINDOW_MENU: &str = "Window";
/// The macOS View menu (module comment), untranslated like [`WINDOW_MENU`].
pub const VIEW_MENU: &str = "View";
/// Its one item.
pub const ENTER_FULL_SCREEN: &str = "Enter Full Screen";

fn label(cx: &App, key: Key, fallback: &str) -> String {
    if cx.has_global::<crate::Strings>() {
        crate::strings::t(cx, key).to_string()
    } else {
        fallback.to_owned()
    }
}

fn label_with_app(cx: &App, key: Key, fallback: String, app: &str) -> String {
    if cx.has_global::<crate::Strings>() {
        crate::strings::tf(cx, key, &[("app", &app)]).to_string()
    } else {
        fallback
    }
}

/// 「关于 …」, for the menu and the window it opens.
pub fn about_label(cx: &App) -> String {
    let name = app_name(cx);
    let key = keys::shell_ui::MENU_ABOUT;
    label_with_app(cx, key, format!("About {name}"), name)
}

fn app_name(cx: &App) -> &'static str {
    cx.try_global::<ShellInfo>()
        .map_or("Drifting", |info| info.app_name)
}

pub fn app_menus(cx: &App) -> Vec<Menu> {
    app_menus_for(cx.platform_info().os, cx)
}

/// The menus for `os`: macOS has the View menu, Windows does not.
pub fn app_menus_for(os: gpui::OperatingSystem, cx: &App) -> Vec<Menu> {
    use keys::shell_ui as k;
    let name = app_name(cx);
    let mut menus = vec![
        Menu::new(name).items([
            MenuItem::action(about_label(cx), About),
            MenuItem::separator(),
            MenuItem::action(label(cx, k::MENU_SETTINGS, "Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu(
                label(cx, k::MENU_SERVICES, "Services"),
                SystemMenuType::Services,
            ),
            MenuItem::separator(),
            MenuItem::action(
                label_with_app(cx, k::MENU_HIDE, format!("Hide {name}"), name),
                Hide,
            ),
            MenuItem::action(label(cx, k::MENU_HIDE_OTHERS, "Hide Others"), HideOthers),
            MenuItem::action(label(cx, k::MENU_SHOW_ALL, "Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(
                label_with_app(cx, k::MENU_QUIT, format!("Quit {name}"), name),
                Quit,
            ),
        ]),
        Menu::new(label(cx, k::MENU_EDIT, "Edit")).items([
            MenuItem::os_action(label(cx, k::MENU_UNDO, "Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(label(cx, k::MENU_REDO, "Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(label(cx, k::MENU_CUT, "Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(label(cx, k::MENU_COPY, "Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(label(cx, k::MENU_PASTE, "Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(
                label(cx, k::MENU_SELECT_ALL, "Select All"),
                SelectAll,
                OsAction::SelectAll,
            ),
        ]),
    ];
    if os == gpui::OperatingSystem::Mac {
        menus.push(
            Menu::new(VIEW_MENU).items([MenuItem::action(ENTER_FULL_SCREEN, ToggleFullScreen)]),
        );
    }
    // Keep `WINDOW_MENU` untranslated so macOS preserves the native Window list.
    menus.push(Menu::new(WINDOW_MENU).items([
        MenuItem::action(label(cx, k::MENU_MINIMIZE, "Minimize"), Minimize),
        MenuItem::action(label(cx, k::MENU_ZOOM, "Zoom"), Zoom),
        MenuItem::separator(),
        MenuItem::action(label(cx, k::MENU_CLOSE_WINDOW, "Close Window"), CloseWindow),
        MenuItem::separator(),
        MenuItem::action(
            label(cx, k::MENU_BRING_ALL_TO_FRONT, "Bring All to Front"),
            BringAllToFront,
        ),
    ]));
    menus
}

/// Sets the menu bar ([`app_menus`]) and, on macOS, hands the View menu's
/// item to AppKit (module comment).
pub fn install(cx: &mut App) {
    let menus = app_menus(cx);
    #[cfg(target_os = "macos")]
    let view = menus
        .iter()
        .position(|menu| menu.name.as_ref() == VIEW_MENU);
    cx.set_menus(menus);
    #[cfg(target_os = "macos")]
    if let Some(view) = view {
        full_screen_to_appkit(view);
    }
}

/// The View menu's first item sends AppKit's `toggleFullScreen:` to the
/// first responder (the key window), as an Xcode template's item does.
/// GPUI adds the menus to the main menu in order, so the View menu is the
/// main menu's item at `view`. Nothing to do without a main menu (tests).
#[cfg(target_os = "macos")]
fn full_screen_to_appkit(view: usize) {
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::NSApplication;

    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main_thread);
    let Ok(view) = isize::try_from(view) else {
        return;
    };
    // SAFETY: on the main thread, AppKit's own menu messages on objects
    // checked for nil, with argument types AppKit declares (`NSInteger`,
    // `SEL`, `id`).
    unsafe {
        let main: *mut AnyObject = msg_send![&*app, mainMenu];
        if main.is_null() {
            return;
        }
        let count: isize = msg_send![main, numberOfItems];
        if view >= count {
            return;
        }
        let top: *mut AnyObject = msg_send![main, itemAtIndex: view];
        let submenu: *mut AnyObject = msg_send![top, submenu];
        if submenu.is_null() {
            return;
        }
        let items: isize = msg_send![submenu, numberOfItems];
        if items == 0 {
            return;
        }
        let item: *mut AnyObject = msg_send![submenu, itemAtIndex: 0isize];
        let _: () = msg_send![item, setAction: sel!(toggleFullScreen:)];
        let _: () = msg_send![item, setTarget: std::ptr::null_mut::<AnyObject>()];
    }
}

/// The app-wide actions that need no window.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| crate::quit::request(cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringAllToFront, cx| cx.activate(true));
    cx.on_action(|_: &Minimize, cx| with_active_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| with_active_window(cx, |window| window.zoom_window()));
    cx.on_action(|_: &CloseWindow, cx| {
        after_dispatch(cx, |cx| {
            if let Some(handle) = cx.active_window() {
                close_window(handle, cx);
            }
        })
    });
    cx.on_action(|_: &ToggleFullScreen, cx| {
        with_active_window(cx, |window| window.toggle_fullscreen())
    });
}

/// Runs `f` once the current dispatch is over. GPUI checks a window out
/// while it dispatches a menu or key action to it, so an app-level handler
/// that updates that window directly gets "window not found" (P0-A pitfall 4).
pub fn after_dispatch(cx: &mut App, f: impl FnOnce(&mut App) + 'static) {
    cx.defer(f);
}

/// 「关闭窗口」: a workspace's window closes as with its red light
/// ([`crate::Workspace::should_close_window`]).
pub fn close_window(handle: gpui::AnyWindowHandle, cx: &mut App) {
    let workspace = handle
        .downcast::<crate::Workspace>()
        .and_then(|handle| handle.entity(cx).ok())
        .map(|workspace| workspace.downgrade());
    let closed = handle.update(cx, |_, window, cx| {
        let close =
            workspace.is_none_or(|ws| crate::Workspace::should_close_window(&ws, window, cx));
        if close {
            // After the fields have heard that they were left.
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    });
    if let Err(error) = closed {
        log::error!("could not close the window: {error:#}");
    }
}

fn with_active_window(cx: &mut App, f: impl FnOnce(&mut gpui::Window) + 'static) {
    after_dispatch(cx, |cx| {
        if let Some(handle) = cx.active_window()
            && let Err(error) = handle.update(cx, |_, window, _| f(window))
        {
            log::error!("could not reach the active window: {error:#}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Action;

    fn menu<'a>(menus: &'a [Menu], name: &str) -> &'a Menu {
        menus
            .iter()
            .find(|menu| menu.name.as_ref() == name)
            .unwrap_or_else(|| panic!("there is a {name} menu"))
    }

    fn actions(menu: &Menu) -> Vec<(&str, &dyn Action, Option<OsAction>)> {
        menu.items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action {
                    name,
                    action,
                    os_action,
                    ..
                } => Some((name.as_ref(), action.as_ref(), *os_action)),
                _ => None,
            })
            .collect()
    }

    #[gpui::test]
    fn the_edit_menu_carries_the_six_system_edit_commands(cx: &mut gpui::TestAppContext) {
        let menus = cx.update(|cx| app_menus(cx));
        let edit = actions(menu(&menus, "Edit"));
        let expected: [(&str, &dyn Action, OsAction); 6] = [
            ("Undo", &Undo, OsAction::Undo),
            ("Redo", &Redo, OsAction::Redo),
            ("Cut", &Cut, OsAction::Cut),
            ("Copy", &Copy, OsAction::Copy),
            ("Paste", &Paste, OsAction::Paste),
            ("Select All", &SelectAll, OsAction::SelectAll),
        ];
        assert_eq!(edit.len(), expected.len());
        for ((name, action, os_action), (want_name, want_action, want_os)) in
            edit.into_iter().zip(expected)
        {
            assert_eq!(name, want_name);
            assert!(action.partial_eq(want_action), "{name}");
            assert!(os_action == Some(want_os), "{name} is the system item");
        }
        assert!(!actions(menu(&menus, WINDOW_MENU)).is_empty());
    }

    /// 2026-12-17: macOS has View › Enter Full Screen (⌃⌘F), as the 0.1
    /// client's default menu did; Windows has no View menu.
    #[gpui::test]
    fn the_view_menu_enters_full_screen_on_macos_only(cx: &mut gpui::TestAppContext) {
        let (mac, windows) = cx.update(|cx| {
            (
                app_menus_for(gpui::OperatingSystem::Mac, cx),
                app_menus_for(gpui::OperatingSystem::Windows, cx),
            )
        });
        let names: Vec<&str> = mac.iter().map(|m| m.name.as_ref()).collect();
        let view = names
            .iter()
            .position(|n| *n == VIEW_MENU)
            .expect("a View menu");
        let window = names.iter().position(|n| *n == WINDOW_MENU).unwrap();
        assert!(view < window, "View comes before Window: {names:?}");
        let items = actions(menu(&mac, VIEW_MENU));
        assert_eq!(items.len(), 1);
        let (name, action, os_action) = items[0];
        assert_eq!(name, ENTER_FULL_SCREEN);
        assert!(action.partial_eq(&ToggleFullScreen));
        assert!(os_action.is_none());
        assert!(windows.iter().all(|m| m.name.as_ref() != VIEW_MENU));
    }

    #[gpui::test]
    fn ctrl_cmd_f_toggles_full_screen_on_macos(cx: &mut gpui::TestAppContext) {
        let (mac, windows) = cx.update(|_| {
            (
                crate::keymap::bindings(gpui::OperatingSystem::Mac, &serde_json::Map::new()),
                crate::keymap::bindings(gpui::OperatingSystem::Windows, &serde_json::Map::new()),
            )
        });
        let full_screen = |b: &(&str, String, Option<&str>)| b.0 == "window::ToggleFullScreen";
        let bound: Vec<_> = mac.iter().filter(|b| full_screen(b)).collect();
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[0].1, "ctrl-cmd-f");
        assert_eq!(bound[0].2, None);
        assert!(!windows.iter().any(full_screen));

        if cx.update(|cx| cx.platform_info().os) != gpui::OperatingSystem::Mac {
            return;
        }
        cx.update(|cx| {
            init(cx);
            crate::keymap::apply(&serde_json::Map::new(), cx);
        });
        let window = cx.add_empty_window();
        window.update(|window, _| window.activate_window());
        assert!(!window.update(|window, _| window.is_fullscreen()));
        window.simulate_keystrokes("ctrl-cmd-f");
        window.run_until_parked();
        assert!(window.update(|window, _| window.is_fullscreen()));
        window.simulate_keystrokes("ctrl-cmd-f");
        window.run_until_parked();
        assert!(!window.update(|window, _| window.is_fullscreen()));
    }
}
