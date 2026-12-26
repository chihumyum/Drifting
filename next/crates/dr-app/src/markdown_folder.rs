//! The first-run Markdown folder step plugs into the existing welcome flow.

use gpui::App;

/// Not on a phone: the system shows an app no folder of the author's, GPUI has no
/// file picker there, and an app that is put away cannot watch one.
pub fn init(cx: &mut App) {
    if cfg!(any(target_os = "ios", target_os = "android")) {
        return;
    }
    dr_shell::mirror::init(cx);
    dr_view_sea::first_run::add_folder_step(cx);
}
