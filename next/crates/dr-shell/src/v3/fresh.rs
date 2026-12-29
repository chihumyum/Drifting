//! Entries just made on the 「新建」 page (r1204, the author's prototype 甲,
//! 「先建后选」): their page shows a row of templates under the title until
//! one is picked or something is written in any of the entry's modules
//! (the author took the recommended 甲 for when the row folds away). Kept
//! for the life of the app only: an entry is not fresh after a restart.
//!
//! The page's template row is a head part (`dr-view-elements`); the shell
//! settles an entry when the author types in one of its bodies
//! ([`wrote`], from F4's `WritingTyped`), the row itself when a template is
//! picked or a field or a table of the entry changes.
use std::collections::BTreeMap;

use gpui::{App, Global};

/// Each with whether it still lives where the page put it for want of a
/// better place (the outermost level, not chosen).
#[derive(Default)]
pub struct FreshEntries(BTreeMap<String, bool>);

impl Global for FreshEntries {}

/// `entry` was just made on the 「新建」 page; `unplaced` when nothing said
/// where it lives, so that a template picked for it decides.
pub fn mark(entry: &str, unplaced: bool, cx: &mut App) {
    cx.default_global::<FreshEntries>()
        .0
        .insert(entry.to_owned(), unplaced);
}

/// Whether `entry` is fresh and nothing said where it lives.
pub fn is_unplaced(entry: &str, cx: &App) -> bool {
    cx.try_global::<FreshEntries>()
        .is_some_and(|fresh| fresh.0.get(entry) == Some(&true))
}

/// Whether `entry` was just made on the 「新建」 page and nothing has been
/// picked or written on it since.
pub fn is_fresh(entry: &str, cx: &App) -> bool {
    cx.try_global::<FreshEntries>()
        .is_some_and(|fresh| fresh.0.contains_key(entry))
}

/// A template was picked on `entry`, or something written in it: its row
/// of templates folds away. Returns whether it was fresh.
pub fn settle(entry: &str, cx: &mut App) -> bool {
    if !is_fresh(entry, cx) {
        return false;
    }
    cx.global_mut::<FreshEntries>().0.remove(entry);
    true
}

/// The author typed in `doc` (F4's `WritingTyped`): the entry whose body it
/// is, if it was fresh, is settled.
pub fn wrote(doc: &str, cx: &mut App) {
    if let Some((entry, _)) = dr_editor::v3::body(doc) {
        settle(&entry, cx);
    }
}
