//! Which way the page in front is being read. What stands over a page comes
//! with its head and as the page is brought back down, and is out of the way
//! while the page is read on: the desktop's row of open documents
//! ([`super::dock`]; the author, 2026-12-27: 「借鉴移动端的一些逻辑，向上滚动内容
//! 时，让药丸自动展开；向下滚动时，让药丸自动收起，变成那个记号小点」). A phone's
//! goes with the finger instead ([`super::phone`]).

use gpui::{App, Context, ScrollHandle, px};

use super::Workspace;
use super::editors::PageView;
use crate::nav::{Page, Target};

/// A page no further on than this shows its head.
pub(super) const HEAD: f32 = 24.0;
/// How far a page is read on before what stands over it goes, and brought
/// back before it comes: more than a finger resting on it moves it.
pub(super) const ON: f32 = 14.0;
pub(super) const BACK: f32 = 28.0;

pub(super) struct Reading {
    page: Option<String>,
    /// Where the page last turned: the least it was on while `back`, the
    /// furthest otherwise.
    turn: f32,
    back: bool,
}

impl Default for Reading {
    fn default() -> Reading {
        Reading {
            page: None,
            turn: 0.0,
            back: true,
        }
    }
}

impl Reading {
    /// The page `page` is `y` px on now. Another page has it as the one
    /// before did, unless it shows its head.
    pub fn at(&mut self, page: &str, y: f32) {
        if self.page.as_deref() != Some(page) {
            *self = Reading {
                page: Some(page.to_owned()),
                turn: y,
                back: self.back || y <= HEAD,
            };
            return;
        }
        self.turn = if self.back {
            self.turn.min(y)
        } else {
            self.turn.max(y)
        };
        let back = if y <= HEAD {
            true
        } else if self.back {
            y - self.turn < ON
        } else {
            self.turn - y > BACK
        };
        if back != self.back {
            self.turn = y;
            self.back = back;
        }
    }

    /// It comes, wherever the page is, until that is read on from there.
    pub fn come(&mut self) {
        self.back = true;
        self.turn = f32::INFINITY;
    }

    /// Whether the page shows its head or is being brought back down.
    pub fn back(&self) -> bool {
        self.back
    }
}

impl Workspace {
    /// The pointer came over the row: it stays when that leaves, until what
    /// is under it is read on (the author, 2026-12-27: 「鼠标移过去hover让它展开，
    /// 再鼠标移走的话，不要让它收起来，除非靠滚动之类的方式让它收起来」).
    pub(super) fn bring_row(&mut self, cx: &mut Context<Self>) {
        match self.filled() {
            Some(place) => self.row_over = Some((place, 0.0)),
            None => self.reading.come(),
        }
        cx.notify();
    }

    /// Whether the row is whole by itself, with no one at it.
    pub(super) fn row_stays(&mut self, cx: &App) -> bool {
        let (page, y) = self.front_read(cx);
        self.reading.at(&page, y);
        let filled = self.filled();
        self.row_over = self.row_over.filter(|(over, _)| Some(*over) == filled);
        match filled {
            Some(_) => self.row_over.is_some(),
            None => self.reading.back(),
        }
    }

    /// A fill under the row was moved `by` px on.
    pub(super) fn read_fill(&mut self, by: f32, cx: &mut Context<Self>) {
        let Some((_, on)) = &mut self.row_over else {
            return;
        };
        *on = (*on + by).max(0.0);
        if *on >= ON {
            self.row_over = None;
            cx.notify();
        }
    }

    /// The page in front and how far on it is, in px; 0 for one that does not
    /// say. The two halves of a split tab are one page.
    pub(super) fn front_read(&self, cx: &App) -> (String, f32) {
        let front = match self.nav.page() {
            Page::New => return ("new".to_owned(), 0.0),
            Page::Home => {
                let home = self.v3_home.as_ref();
                let y = home.map_or(0.0, |home| desk_read(home.entity_id(), cx));
                return ("home".to_owned(), y);
            }
            Page::Target(target) => target,
        };
        match self.nav.active_tab().filter(|_| !self.is_phone()) {
            Some(tab) => {
                let on = tab.leaves().map(|leaf| self.page_read(&leaf.target, cx));
                (tab.key(), on.sum())
            }
            None => (front.key(), self.page_read(&front, cx)),
        }
    }

    fn page_read(&self, target: &Target, cx: &App) -> f32 {
        let Some(page) = self.editors.get(&target.key()) else {
            return 0.0;
        };
        if let Some(entry) = &page.v3 {
            read_to(entry.read(cx).scroll_handle())
        } else if let Some(module) = &page.module {
            desk_read(module.view.entity_id(), cx)
        } else {
            page.view.as_ref().map_or(0.0, |view: &PageView| {
                view.prose(cx).read(cx).scroll_y().0.max(0.0) as f32
            })
        }
    }
}

fn desk_read(view: gpui::EntityId, cx: &App) -> f32 {
    crate::pages::desk_scroll(view, cx).map_or(0.0, |scroll| read_to(&scroll))
}

/// How far on `scroll` is, no further than it goes. A push against either end
/// takes the offset past it until the next layout brings it back: nothing was
/// read on, nor back again (the author, 2026-12-28: 「尽管滑不动，底部的药丸行也会
/// 抽动」).
fn read_to(scroll: &ScrollHandle) -> f32 {
    let y = -f32::from(scroll.offset().y);
    if scroll.bounds().size.height <= px(0.0) {
        // Not laid out yet: there is no end to it.
        return y.max(0.0);
    }
    y.clamp(0.0, f32::from(scroll.max_offset().y).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_on_and_brought_back() {
        let mut reading = Reading::default();
        let mut at = |page: &str, y: f32| {
            reading.at(page, y);
            reading.back()
        };
        assert!(at("a", 0.0), "its head");
        assert!(!at("a", HEAD + 4.0), "read on");
        at("a", 400.0);
        assert!(!at("a", 400.0 - BACK), "a finger resting on it");
        assert!(at("a", 399.0 - BACK), "brought back");
        assert!(at("a", 398.0 - BACK + ON));
        assert!(!at("a", 399.0 - BACK + ON), "and read on again");
        assert!(!at("b", 300.0), "another page, where it was read");
        assert!(at("b", HEAD), "its head, however little that is back");
        assert!(at("a", 300.0), "as the page before had it");
        assert!(!at("a", 300.0 + ON));
    }

    /// The author, 2026-12-27: 「鼠标移过去hover让它展开，再鼠标移走的话，不要让它
    /// 收起来，除非靠滚动之类的方式让它收起来」.
    #[test]
    fn what_was_brought_stays_until_the_page_is_read_on() {
        let mut reading = Reading::default();
        reading.at("a", 300.0);
        reading.at("a", 400.0);
        assert!(!reading.back());
        reading.come();
        for y in [400.0, 400.0, 399.0 + ON] {
            reading.at("a", y);
            assert!(reading.back(), "{y}");
        }
        reading.at("a", 400.0 + ON);
        assert!(!reading.back());
    }
}
