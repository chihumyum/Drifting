//! What is open, in the order of the row it stands in: Project Home and the
//! tabs, one like another.
//!
//! Project Home is a page among the others (the author, 2026-12-26, of the
//! phone: 「它应该和其他药丸一样，都是Tab可以关闭的那种」; 2026-12-28, of the
//! desktop: 「是不是桌面端可以对齐一些移动端的行为？」): it has a place in the
//! row, goes when it is closed, and comes back as the last one when the torii
//! brings it. With every other closed it is what is left, and cannot be
//! closed. The desktop's row is [`super::dock`], a phone's its foot
//! ([`super::phone`]).

use dr_i18n::keys;
use dr_ui::{
    sand::{self, Icon, KindMark},
    tokens::color::Rgb,
};
use gpui::{
    AnyElement, App, Context, ElementId, Hsla, IntoElement as _, SharedString, Window, div,
    prelude::*, px,
};

use super::phone::Stand;
use super::{Workspace, title_of};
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

/// What is kept of the papers beside the navigator's tabs.
#[derive(Clone, Debug)]
pub(super) struct Papers {
    /// How many tabs stand before Project Home; none while it is closed.
    pub home: Option<usize>,
    /// The tabs when that was so, each by the pages in it.
    were: Vec<Vec<String>>,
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

/// Project Home's mark among the papers of a phone.
const HOME_MARK: f32 = 18.0;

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

    /// How wide what its mark shows is, at its own size.
    pub fn mark_width(&self, book: &Book) -> f32 {
        match &self.target {
            None => Icon::Torii.ink_width(HOME_MARK),
            Some(target) => book.mark(target).0.ink_width(self.preview),
        }
    }

    /// Its mark, `scale` times its size: hollow for a preview.
    pub fn mark(&self, id: String, book: &Book, ink: Hsla, scale: f32) -> AnyElement {
        let Some(target) = &self.target else {
            return sand::icon(Icon::Torii, HOME_MARK * scale, ink).into_any_element();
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
        if let Some(home) = self.papers.home {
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
    /// as it is in front. Asked once a frame, and before the row is changed.
    pub(super) fn settle_papers(&mut self) {
        let now = pages_of(&self.nav);
        let papers = &mut self.papers;
        papers.home = match papers.home {
            Some(home) => Some(home_among(home, &papers.were, &now)),
            None => (self.nav.page() == Page::Home).then_some(now.len()),
        };
        papers.were = now;
    }

    /// A book's saved layout was read: `home` is where Project Home stood.
    pub(super) fn papers_restored(&mut self, home: Option<usize>) {
        self.papers = Papers {
            home,
            were: pages_of(&self.nav),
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

    /// The page is seen again: nothing fills over it, no panel beside it.
    fn clear_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_phone() {
            self.stand_at(Stand::Paper, window, cx);
        } else {
            self.exit_fill(window, cx);
        }
    }

    /// Brings the paper at `index` forward, alone.
    pub(super) fn bring_paper(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_page(window, cx);
        if let Some(paper) = self.papers().get(index).copied() {
            self.bring(paper);
            self.changed(cx);
        }
    }

    /// The next (`1`) or the one before (`-1`) along the row, round its ends;
    /// from the 「新建」 page its first or its last.
    pub(super) fn cycle_papers(&mut self, step: isize, cx: &mut Context<Self>) {
        self.settle_papers();
        let papers = self.papers();
        let from = self.front_paper().map(|i| i as isize);
        let from = from.unwrap_or(if step > 0 { -1 } else { 0 });
        let to = (from + step).rem_euclid(papers.len().max(1) as isize) as usize;
        if let Some(paper) = papers.get(to).copied() {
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
        self.papers.home = papers.iter().position(|p| *p == Paper::Home);
        self.settle_papers();
        self.changed(cx);
    }

    /// Project Home is all there is, and cannot be closed.
    pub(super) fn home_alone(&self) -> bool {
        self.papers() == [Paper::Home]
    }

    /// Whether the page in front can be closed.
    pub(super) fn front_closes(&self) -> bool {
        !self.home_alone() || self.nav.creating()
    }

    /// Closes the paper at `index`. In front, it gives way to the one after
    /// it, else to the one before.
    pub(super) fn close_paper(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settle_papers();
        let papers = self.papers();
        let Some(paper) = papers.get(index).copied() else {
            return;
        };
        if self.home_alone() {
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
            Paper::Home => self.papers.home = None,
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
        let closed = (self.nav.clone(), self.papers.home);
        self.nav.go_home();
        for i in (0..count).rev() {
            self.nav.close(i);
        }
        self.settle_papers();
        self.papers.closed = Some(closed);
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
    pub(super) fn reopen_papers(&mut self, cx: &mut Context<Self>) {
        let Some((nav, home)) = self.papers.closed.take() else {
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
        self.clear_page(window, cx);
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

/// The tabs of `nav`, each by the pages in it.
fn pages_of(nav: &Navigator) -> Vec<Vec<String>> {
    let pages = |tab: &Tab| tab.leaves().map(|leaf| leaf.target.key()).collect();
    nav.tabs().iter().map(pages).collect()
}

/// How many of the open tabs stand before Project Home's paper, once the
/// tabs that were `were` (each by the pages in it) are `now`: it stays after
/// the one it stood behind as tabs come and go, are joined to one or taken
/// apart, and one opened comes after everything.
fn home_among(home: usize, were: &[Vec<String>], now: &[Vec<String>]) -> usize {
    if now.len() == were.len() {
        // At most another tab in the place of one: a preview's.
        return home.min(now.len());
    }
    let (before, after) = were.split_at(home.min(were.len()));
    let of = |tabs: &[Vec<String>], tab: &[String]| tabs.iter().flatten().any(|p| tab.contains(p));
    if let Some(last) = now.iter().rposition(|tab| of(before, tab)) {
        return last + 1;
    }
    let first = now.iter().position(|tab| of(after, tab));
    first.unwrap_or(home).min(now.len())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_home_keeps_its_place_among_the_papers() {
        // A letter a page, a word a tab.
        let tabs = |tabs: &str| -> Vec<Vec<String>> {
            let tabs = tabs.split_whitespace();
            tabs.map(|tab| tab.chars().map(String::from).collect())
                .collect()
        };
        let among = |home, were: &str, now: &str| home_among(home, &tabs(were), &tabs(now));
        assert_eq!(among(0, "", "a"), 0, "one opened comes after it");
        assert_eq!(among(1, "a b", "a b c"), 1);
        assert_eq!(among(2, "a b c", "b c"), 1, "one before it closed");
        assert_eq!(among(1, "a b c", "a b"), 1, "one after it closed");
        assert_eq!(
            among(2, "a b c", "a x c"),
            2,
            "a preview in another's place"
        );
        assert_eq!(among(2, "a b c", ""), 0, "all of them closed");
        assert_eq!(among(5, "a b", "a b"), 2, "never past the last");
        assert_eq!(among(2, "a b", "ab"), 1, "the two before it made one");
        assert_eq!(
            among(2, "a b c", "b ac"),
            2,
            "one after joined to one before"
        );
        assert_eq!(
            among(1, "ab c", "a b c"),
            2,
            "the one before it taken apart"
        );
    }
}
