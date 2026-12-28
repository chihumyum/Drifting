//! Canonical v3 fields, level displays and selectors.
pub mod category;
pub mod create_page;
pub mod data;
pub mod dialogs;
pub mod fields;
pub mod menu;
mod page;
pub mod panel;
pub mod patches;
pub mod retained;
pub mod storyline;
pub mod swatch;
pub mod template_row;
pub use fields::Fields;

pub fn init(cx: &mut gpui::App) {
    fields::v3::register(cx);
    patches::register(cx);
    storyline::init_v3(cx);
    panel::v3::register(cx);
    dr_view_peek::init(cx);
    category::v3::register(cx);
    menu::v3::register(cx);
    // r1204: the 「新建」 page and the row of templates under a new
    // entry's title (the author's prototype 甲).
    create_page::register(cx);
    template_row::register(cx);
    retained::register(cx);
    dr_shell::v3::add_level_display(cx, "board", |host, _, cx| {
        panel::v3::make(host, panel::v3::Display::Board, cx)
    });
}

#[cfg(test)]
mod release_tests;
