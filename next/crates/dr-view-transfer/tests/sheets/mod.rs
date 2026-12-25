//! A phone's file sheets, for the tests: the "author" picks [`Phone::pick`]
//! and takes or leaves what is handed over.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dr_ui::files::{Ask, Sheets, set_sheets};
use futures::channel::oneshot;
use gpui::App;

#[derive(Default)]
pub struct Phone {
    /// What is picked next, copied as the picker does.
    pub pick: RefCell<Vec<PathBuf>>,
    pub asked: RefCell<Vec<Ask>>,
    /// The file on the share sheet, and its answer.
    pub shown: RefCell<Option<(PathBuf, oneshot::Sender<bool>)>>,
}

impl Phone {
    /// Every file panel is this phone's; copies go through `folder`.
    pub fn new(folder: &Path, cx: &mut App) -> Rc<Self> {
        let phone = Rc::new(Self::default());
        set_sheets(Rc::new(Installed(phone.clone())), folder.to_owned(), cx);
        phone
    }

    pub fn answer(&self, taken: bool) {
        let (_, answer) = self.shown.take().expect("a file is on the sheet");
        answer.send(taken).unwrap();
    }
}

struct Installed(Rc<Phone>);

impl Sheets for Installed {
    fn choose(&self, ask: Ask, into: PathBuf, _: &mut App) -> oneshot::Receiver<Vec<PathBuf>> {
        self.0.asked.borrow_mut().push(ask);
        let (tx, rx) = oneshot::channel();
        let copies = self.0.pick.take().into_iter().map(|from| {
            let to = into.join(from.file_name().unwrap());
            std::fs::copy(&from, &to).unwrap();
            to
        });
        tx.send(copies.collect()).ok();
        rx
    }

    fn share(&self, file: PathBuf, _: &mut App) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        self.0.shown.replace(Some((file, tx)));
        rx
    }
}

/// How many folders files are passing through now.
pub fn passing(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |found| found.count())
}
