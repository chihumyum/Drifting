//! The first-run Markdown folder step plugs into the existing welcome flow.

use gpui::App;

pub fn init(cx: &mut App) {
    dr_shell::mirror::init(cx);
    dr_view_sea::first_run::add_folder_step(cx);
}
