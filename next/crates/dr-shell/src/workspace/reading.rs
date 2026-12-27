//! Which way the page in front is being read. What stands over a page comes
//! with its head and as the page is brought back down, and is out of the way
//! while the page is read on: × on a phone ([`super::phone`]), and the
//! desktop's row of open documents ([`super::dock`]; the author, 2026-12-27:
//! 「借鉴移动端的一些逻辑，向上滚动内容时，让药丸自动展开；向下滚动时，让药丸
//! 自动收起，变成那个记号小点」).

use gpui::App;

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
    /// The page `page` is `y` px on now. Whether it is another than before:
    /// come to where it was read, it is not on its way back.
    pub fn at(&mut self, page: &str, y: f32) -> bool {
        if self.page.as_deref() != Some(page) {
            *self = Reading {
                page: Some(page.to_owned()),
                turn: y,
                back: y <= HEAD,
            };
            return true;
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
        false
    }

    /// No page is in front; the next is another.
    pub fn leave(&mut self) {
        self.page = None;
    }

    pub fn away(&self) -> bool {
        self.page.is_none()
    }

    /// Whether the page shows its head or is being brought back down.
    pub fn back(&self) -> bool {
        self.back
    }
}

impl Workspace {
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
        let on = if let Some(entry) = &page.v3 {
            -f32::from(entry.read(cx).scroll_handle().offset().y)
        } else if let Some(module) = &page.module {
            desk_read(module.view.entity_id(), cx)
        } else {
            page.view.as_ref().map_or(0.0, |view: &PageView| {
                view.prose(cx).read(cx).scroll_y().0 as f32
            })
        };
        on.max(0.0)
    }
}

fn desk_read(view: gpui::EntityId, cx: &App) -> f32 {
    crate::pages::desk_scroll(view, cx).map_or(0.0, |scroll| -f32::from(scroll.offset().y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_on_and_brought_back() {
        let mut reading = Reading::default();
        assert!(reading.at("a", 0.0) && reading.back(), "its head");
        assert!(!reading.at("a", HEAD + 4.0) && !reading.back(), "read on");
        reading.at("a", 400.0);
        reading.at("a", 400.0 - BACK);
        assert!(!reading.back(), "a finger resting on it");
        reading.at("a", 399.0 - BACK);
        assert!(reading.back(), "brought back");
        reading.at("a", 398.0 - BACK + ON);
        assert!(reading.back());
        reading.at("a", 399.0 - BACK + ON);
        assert!(!reading.back(), "and read on again");
        reading.at("a", HEAD);
        assert!(reading.back(), "its head, however little that is back");
        assert!(
            reading.at("b", 300.0) && !reading.back(),
            "where it was read"
        );
        assert!(reading.at("a", 0.0) && reading.back());
    }
}
