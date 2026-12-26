//! What a page begins with, for its slip among a phone's open papers
//! (`dr_shell::pages::set_paper_preview`): an entry's, and a book view's of
//! an entry, as a board's card draws it ([`super::preview`]); a picture of
//! the material library itself.
use super::preview::{self, CardPreviews, Marks, Part};
use super::*;
use dr_shell::pages::PageViewHost;
use std::path::PathBuf;

pub(super) fn register(cx: &mut App) {
    dr_shell::pages::set_paper_preview(cx, |target, page, width, window, cx| match target {
        Target::Entry { id, .. } | Target::Book(id) | Target::BookLane { entry: id, .. } => {
            entry(id.as_str(), page, width, window, cx)
        }
        Target::Material(id) => picture(id.as_str(), page, window, cx),
        Target::Template(_) | Target::BookView(_) | Target::Module(_) => None,
    });
}

fn entry(
    id: &str,
    page: &PageViewHost,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    preview::card_previews(page, cx);
    let shown = CardPreviews::of(cx, id);
    // Nothing tells the desk that a read is done: it looks again.
    let coming = shown.as_ref().is_some_and(|shown| {
        let waits = |part: &Part| matches!(part, Part::Prose { waiting: true, .. });
        shown.parts.iter().any(waits)
    });
    dr_ui::anim::keep_going(coming || CardPreviews::reading(cx), window);
    let Some(shown) = shown else {
        // An empty slip until the book was read, not a mark that goes again.
        let unread = !CardPreviews::read_once(cx, &page.book_id);
        return unread.then(|| div().into_any_element());
    };
    if shown.is_empty() {
        return None;
    }
    let theme = Theme::of(window, cx);
    let key = format!("phone-slip-preview-{id}");
    let marks = Marks::Drawn(&page.book);
    let drawn = preview::preview(
        &key,
        Some(id),
        &shown,
        width,
        None,
        &marks,
        &theme,
        window,
        cx,
    );
    Some(drawn.into_any_element())
}

/// Where each picture's file is, by the picture; none while it is looked for
/// or has none.
#[derive(Default)]
struct Files(HashMap<String, Option<PathBuf>>);

impl Global for Files {}

fn picture(id: &str, page: &PageViewHost, window: &Window, cx: &mut App) -> Option<AnyElement> {
    let material = page.book.material_info(id)?;
    if material.kind != "image" {
        return None;
    }
    let asset = material.asset.clone()?;
    match cx.default_global::<Files>().0.get(&asset) {
        Some(Some(path)) => {
            let picture = img(path.clone()).size_full().object_fit(ObjectFit::Cover);
            Some(picture.into_any_element())
        }
        Some(None) => None,
        None => {
            cx.default_global::<Files>().0.insert(asset.clone(), None);
            let library = page.library.clone();
            let looked_for = asset.clone();
            let file = cx.background_spawn(async move {
                dr_view_page::custom::picture_with_ratio(&library, &looked_for).map(|(p, _)| p)
            });
            window
                .spawn(cx, async move |cx| {
                    let file = file.await;
                    cx.update(|window, cx| {
                        cx.default_global::<Files>().0.insert(asset, file);
                        window.refresh();
                    })
                    .ok();
                })
                .detach();
            None
        }
    }
}
