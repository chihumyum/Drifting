//! A page's end: the room under the text.
//!
//! Nothing else is drawn here. The chapter-end three-stone mark (`⁂`) and its
//! actions are gone (`docs/rust-rewrite/kernel-v5.md` §15, item 34), and the
//! empty-page shortcut table is removed (author decision 2026-12-02) so empty
//! prose stays clean paper.

use dr_editor::page::PageInfo;
use dr_ui::tokens::page as tk;
use gpui::{Context, InteractiveElement as _, IntoElement, Render, Styled as _, Window, div, px};

pub struct PageEnd {
    page: PageInfo,
}

impl PageEnd {
    pub fn new(page: &PageInfo) -> Self {
        PageEnd { page: page.clone() }
    }

    pub fn set_page(&mut self, page: &PageInfo) {
        self.page = page.clone();
    }

    /// The facts it shows.
    pub fn page(&self) -> &PageInfo {
        &self.page
    }

    /// Whether it draws the empty page's hint (removed; always `false`).
    pub fn shows_hint(&self) -> bool {
        false
    }
}

impl Render for PageEnd {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let selector = format!("page-end-{}", self.page.doc);
        div()
            .debug_selector(move || selector)
            .w_full()
            .pb(px(tk::BOTTOM))
    }
}
