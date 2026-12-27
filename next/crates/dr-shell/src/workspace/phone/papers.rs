//! The papers open on a phone: Project Home and the tabs, one like another.
//!
//! On the desktop Project Home is what shows while no tab is in front, and
//! has no pill. Here it is a paper among the others (the author, 2026-12-26:
//! 「它应该和其他药丸一样，都是Tab可以关闭的那种」): it has a place in the
//! row, goes when it is closed, and comes back as the last one when the torii
//! brings it. With every other paper closed it is what is left, and cannot
//! be closed.

use dr_i18n::keys;
use dr_ui::{
    sand::{self, Icon, KindMark},
    tokens::color::Rgb,
};
use gpui::{
    AnyElement, App, Context, ElementId, Hsla, IntoElement as _, SharedString, Window, div,
    prelude::*, px,
};

use super::super::{Workspace, title_of};
use super::stand::{self, Stand};
use crate::book::Book;
use crate::nav::{Navigator, Open, Page, Tab, Target};
use crate::strings::{t, tp};

/// Which paper of the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Paper {
    Home,
    /// The tab at this place of the navigator's.
    Tab(usize),
}

/// What the phone keeps of its papers beside the navigator's tabs.
#[derive(Clone, Debug)]
pub(in crate::workspace) struct Papers {
    /// How many tabs stand before Project Home; none while it is closed.
    pub home: Option<usize>,
    /// The tabs' keys when that was so.
    were: Vec<String>,
    /// What 「全部关闭」 closed last, for the notice's 「撤销」.
    closed: Option<(Navigator, Option<usize>)>,
}

impl Default for Papers {
    fn default() -> Papers {
        Papers {
            home: Some(0),
            were: Vec::new(),
            closed: None,
        }
    }
}

/// A paper as its pill and its card say it.
pub(super) struct Face {
    /// Who it is, from one frame to the next.
    pub key: String,
    pub name: SharedString,
    /// Project Home has none.
    pub target: Option<Target>,
    /// The next page opened takes its place.
    pub preview: bool,
}

impl Face {
    /// The colour of its mark, if it has one of its own.
    pub fn color(&self, book: &Book) -> Option<Rgb> {
        book.mark(self.target.as_ref()?).1
    }

    /// Its mark, `scale` times its size: hollow for a preview.
    pub fn mark(&self, id: String, book: &Book, ink: Hsla, scale: f32) -> AnyElement {
        let Some(target) = &self.target else {
            return sand::icon(Icon::Torii, 18.0 * scale, ink).into_any_element();
        };
        let (kind, color): (sand::Kind, Option<Rgb>) = book.mark(target);
        let mark = KindMark::new(ElementId::Name(id.into()), kind)
            .hollow(self.preview)
            .scale(scale);
        match color {
            Some(color) => mark.color(color),
            None => mark,
        }
        .into_any_element()
    }
}

impl Workspace {
    /// The papers in the row's order.
    pub(super) fn papers(&self) -> Vec<Paper> {
        let tabs = self.nav.tabs().len();
        let mut papers: Vec<Paper> = (0..tabs).map(Paper::Tab).collect();
        if let Some(home) = self.phone.papers.home {
            papers.insert(home.min(tabs), Paper::Home);
        }
        papers
    }

    pub(super) fn faces(&self, cx: &App) -> Vec<Face> {
        let face = |paper| {
            let tab = match paper {
                Paper::Tab(i) => self.nav.tabs().get(i),
                Paper::Home => None,
            };
            let Some(tab) = tab else {
                return Face {
                    key: "home".into(),
                    name: t(cx, keys::project_home::KICKER),
                    target: None,
                    preview: false,
                };
            };
            let leaf = tab.focused();
            Face {
                key: tab.key(),
                name: title_of(&self.book, &leaf.target, cx),
                target: Some(leaf.target.clone()),
                preview: leaf.preview,
            }
        };
        self.papers().into_iter().map(face).collect()
    }

    /// The place in the row of the paper in front; none while the 「新建」
    /// page is.
    pub(super) fn front_paper(&self) -> Option<usize> {
        let front = match (self.nav.active_index(), self.nav.page()) {
            (Some(i), _) => Paper::Tab(i),
            (None, Page::New) => return None,
            (None, _) => Paper::Home,
        };
        self.papers().iter().position(|paper| *paper == front)
    }

    /// Project Home keeps its place as tabs come and go, and has one as soon
    /// as it is in front. Asked once a frame, and before a paper is closed.
    pub(super) fn settle_papers(&mut self) {
        let now: Vec<String> = self.nav.tabs().iter().map(Tab::key).collect();
        let papers = &mut self.phone.papers;
        papers.home = match papers.home {
            Some(home) => Some(stand::home_among(home, &papers.were, &now)),
            None => (self.nav.page() == Page::Home).then_some(now.len()),
        };
        papers.were = now;
    }

    /// A book's saved layout was read: `home` is where Project Home stood.
    pub(in crate::workspace) fn papers_restored(&mut self, home: Option<usize>) {
        self.phone.papers = Papers {
            home,
            were: self.nav.tabs().iter().map(Tab::key).collect(),
            closed: None,
        };
        self.settle_papers();
        // Another book's.
        self.toast.take_if(|toast| toast.papers);
    }

    fn bring(&mut self, paper: Paper) {
        match paper {
            Paper::Home => self.nav.go_home(),
            Paper::Tab(i) => self.nav.activate(i),
        };
    }

    /// Brings the paper at `index` forward, alone.
    pub(super) fn bring_paper(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stand_at(Stand::Paper, window, cx);
        if let Some(paper) = self.papers().get(index).copied() {
            self.bring(paper);
            self.changed(cx);
        }
    }

    /// Keeps the paper at `index`: the next page opened comes beside it, not
    /// in its place.
    pub(super) fn keep_paper(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(Paper::Tab(i)) = self.papers().get(index).copied() else {
            return;
        };
        let target = self.nav.tabs().get(i).map(|tab| &tab.focused().target);
        if let Some(target) = target.cloned() {
            self.promote(&target, cx);
        }
    }

    /// Puts the paper at `from` where the one at `to` is; the ones between
    /// give way.
    pub(super) fn move_paper(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.settle_papers();
        let mut papers = self.papers();
        if from == to || from.max(to) >= papers.len() {
            return;
        }
        let paper = papers.remove(from);
        papers.insert(to, paper);
        if let Paper::Tab(i) = paper {
            let before = papers[..to].iter().filter(|p| **p != Paper::Home);
            self.nav.reorder(i, before.count());
        }
        self.phone.papers.home = papers.iter().position(|p| *p == Paper::Home);
        self.settle_papers();
        self.changed(cx);
    }

    /// Whether the page in front can be closed: Project Home alone cannot.
    pub(super) fn front_closes(&self) -> bool {
        self.papers() != [Paper::Home] || self.nav.creating()
    }

    /// Closes the paper at `index`. In front, it gives way to the one after
    /// it, else to the one before.
    pub(super) fn close_paper(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settle_papers();
        let papers = self.papers();
        let Some(paper) = papers.get(index).copied() else {
            return;
        };
        if papers == [Paper::Home] {
            return;
        }
        if self.front_paper() == Some(index) {
            let next = papers.get(index + 1);
            let beside = next.or_else(|| papers.get(index.checked_sub(1)?));
            if let Some(beside) = beside.copied() {
                self.bring(beside);
            }
        }
        match paper {
            Paper::Home => self.phone.papers.home = None,
            Paper::Tab(i) => {
                self.nav.close(i);
            }
        }
        self.settle_papers();
        self.changed(cx);
    }

    /// 「全部关闭」: Project Home is what is left. The notice opens them
    /// again.
    pub(super) fn close_papers(&mut self, cx: &mut Context<Self>) {
        self.settle_papers();
        let count = self.nav.tabs().len();
        if count == 0 {
            return;
        }
        let closed = (self.nav.clone(), self.phone.papers.home);
        self.nav.go_home();
        for i in (0..count).rev() {
            self.nav.close(i);
        }
        self.settle_papers();
        self.phone.papers.closed = Some(closed);
        self.changed(cx);
        let said = tp(
            cx,
            keys::phone::TABS_CLOSED,
            count as u64,
            &[("count", &count)],
        );
        self.offer_papers(said, cx);
    }

    /// The papers 「全部关闭」 closed, open as they were; what was opened
    /// since stays, after them.
    pub(in crate::workspace) fn reopen_papers(&mut self, cx: &mut Context<Self>) {
        let Some((nav, home)) = self.phone.papers.closed.take() else {
            return;
        };
        let since: Vec<Target> = self
            .nav
            .tabs()
            .iter()
            .map(|tab| tab.focused().target.clone())
            .collect();
        let book = self.book.clone();
        self.nav = Navigator::restored(nav, |target| book.exists(target));
        for target in since {
            let beside = Open {
                activate: false,
                ..Open::KEEP
            };
            self.nav.open(target, beside);
        }
        self.papers_restored(home);
        self.changed(cx);
    }

    /// The 「新建」 page, over whatever was in front.
    pub(super) fn new_paper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stand_at(Stand::Paper, window, cx);
        self.nav.go_new();
        self.changed(cx);
    }

    /// Off the 「新建」 page, back to the one it was opened over; whether it
    /// was in front.
    pub(super) fn leave_new(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.nav.creating() {
            return false;
        }
        if !self.nav.back() || self.nav.creating() {
            self.nav.go_home();
        }
        self.changed(cx);
        true
    }
}

/// A mark in the middle of what it stands for.
pub(super) fn centered(mark: AnyElement, size: f32) -> gpui::Div {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
}
