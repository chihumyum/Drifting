//! What the import says by itself, in the notification centre: books of the
//! author's that are on this device or in 0.1's cloud and will not come along
//! unless the author does something.

use dr_account::LibraryOwner;
use dr_i18n::{Key, keys};
use dr_shell::notifications::{NoticeAction, Notifications, Source};
use dr_shell::{Services, Settings, t};
use gpui::App;

use dr_i18n::keys::import::v1::notice as k;

/// The device value: that 0.1's library here did not come into the account
/// was said on this device ([`k::LEFT_BEHIND`]).
pub const LEFT_BEHIND: &str = "import.v1_left_behind";

/// What was said while the library now open is open.
#[derive(Default)]
pub(crate) struct Told {
    open: Option<LibraryOwner>,
    /// (sentence, its notice).
    posted: Vec<(Key, u64)>,
    /// The author's books in this device's own library as a sign-in was about
    /// to open the account's in its place.
    before_sign_in: usize,
}

impl Told {
    /// `owner`'s library is the open one: what was said over another is over.
    pub(crate) fn now_open(&mut self, owner: &LibraryOwner, cx: &mut App) {
        if self.open.as_ref() != Some(owner) {
            for (_, id) in self.posted.drain(..) {
                Notifications::remove(id, cx);
            }
            self.open = Some(owner.clone());
        }
        let left_here = std::mem::take(&mut self.before_sign_in);
        if left_here > 0 && matches!(owner, LibraryOwner::Account { .. }) {
            self.say(k::KEPT_LOCAL, false, cx);
        }
    }

    /// A library is about to be let go of.
    pub(crate) fn releasing(&mut self, cx: &App) {
        let signed_in = cx
            .try_global::<dr_view_account::Service>()
            .is_some_and(|svc| svc.state.user.is_some());
        // The registry names the account's library by now, so whose this one
        // is comes from when it opened.
        self.before_sign_in = if signed_in && self.open == Some(LibraryOwner::Local) {
            own_books(cx)
        } else {
            0
        };
    }

    /// Nobody is signed in, and the 0.1 books here are an account's.
    pub(crate) fn sign_in(&mut self, cx: &mut App) {
        self.say(k::SIGN_IN, true, cx);
    }

    /// The account is empty here and in this client's cloud, not in 0.1's.
    pub(crate) fn in_old_cloud(&mut self, cx: &mut App) {
        self.say(k::IN_OLD_CLOUD, false, cx);
    }

    /// The account's own 0.1 library is here and was not imported, and no
    /// longer can be: the account has books. Once on a device.
    pub(crate) fn left_behind(&mut self, cx: &mut App) {
        self.say(k::LEFT_BEHIND, false, cx);
        Settings::set_device_memory(cx, LEFT_BEHIND, Some(true.into()));
    }

    fn say(&mut self, sentence: Key, sign_in: bool, cx: &mut App) {
        if self.posted.iter().any(|(said, _)| *said == sentence) {
            return;
        }
        let text = t(cx, sentence);
        let id = if sign_in {
            let action = NoticeAction {
                label: t(cx, keys::auth::SIGN_IN),
                run: std::rc::Rc::new(|_, window, cx| {
                    dr_view_account::open_auth_dialog(window, cx)
                }),
            };
            Notifications::post_with(Source::Import, text, action, cx)
        } else {
            Notifications::post(Source::Import, text, cx)
        };
        self.posted.push((sentence, id));
    }
}

/// Whether [`Told::left_behind`] is still to be said for an account's 0.1
/// library here: not on this device yet, and no import went into the open one.
pub(crate) fn may_be_left_behind(cx: &App) -> bool {
    let said = Settings::device_memory(cx, LEFT_BEHIND).is_some();
    !said
        && cx
            .try_global::<Services>()
            .and_then(|s| s.library.as_ref())
            .is_some_and(|ws| {
                ws.library()
                    .local_read(|c| Ok(dr_import_v1::receipt::imported_any(c)?))
                    .is_ok_and(|imported| !imported)
            })
}

pub(crate) fn has_own_books(cx: &App) -> bool {
    own_books(cx) > 0
}

/// How many books in the open library are the author's: not the samples, and
/// not in Recently Deleted.
fn own_books(cx: &App) -> usize {
    let Some(ws) = cx.try_global::<Services>().and_then(|s| s.library.as_ref()) else {
        return 0;
    };
    let samples = dr_import_v1::sample_book_ids();
    dr_view_shelf::data::ShelfData::load(ws).map_or(0, |shelf| {
        shelf
            .books
            .iter()
            .filter(|b| !samples.contains(&b.id))
            .count()
    })
}
