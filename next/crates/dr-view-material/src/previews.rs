//! Small previews of materials, made once and shared by every view that
//! lists materials (the 素材库 panel, M23's cards): an image's or a PDF's
//! thumbnail, a note's first words.
//!
//! - Asked for and not there yet, a preview is made off the main thread
//!   and the windows are drawn again when it is ready; until then the
//!   caller shows its stand-in (a glyph, the kind's name).
//! - A thumbnail comes from the asset's thumbnail (made at import), else
//!   from its display copy or source, decoded small; a PDF without a
//!   thumbnail has its first page rendered small. An image only the system
//!   can decode (HEIC, HEIF, AVIF) without them gets its display copy and
//!   thumbnail made here and kept (`import::make_missing_copies`); other
//!   images' stand-in thumbnails are not written back.
//! - A note's first words are read from its prose document and read again
//!   when it changes (F3's bus).
//!
//! Without a library (tests, captures without one) there are no previews.

use std::collections::{HashMap, HashSet};

use dr_workspace::{Actor, Workspace as Library, WsEvent};
use futures::FutureExt as _;
use gpui::{App, Global};
use serde_json::json;

use crate::media::{self, PdfDoc, Picture};
use crate::page::MediaKind;

/// The longest side a thumbnail is decoded at (matches `import::THUMB_SIDE`
/// so two-column masonry tiles stay crisp on 2× Retina displays).
pub const SIDE: u32 = 256;
/// How many characters of a note's beginning are kept.
pub const WORDS: usize = 80;

enum Slot<T> {
    Loading,
    Ready(T),
    Missing,
    /// The library has the file, but it is no longer on the disk.
    Gone,
}

#[derive(Default)]
struct Previews {
    lib: Option<Library>,
    thumbs: HashMap<String, Slot<Picture>>,
    pages: HashMap<String, Slot<usize>>,
    words: HashMap<String, Slot<String>>,
    /// Assets whose file went or came back since their thumbnail was made.
    stale: HashSet<String>,
    /// How often each asset's thumbnail was asked for: only what was looked
    /// up last counts.
    looks: HashMap<String, u32>,
    _sub: Option<dr_workspace::events::Subscription>,
}

impl Global for Previews {}

/// The cache, over the app's library (the shell's `Services`). While the
/// shell lets go of the library (a swap) nothing here takes it up again.
fn previews(cx: &mut App) -> &mut Previews {
    if !cx.has_global::<Previews>() {
        let lib = cx
            .try_global::<dr_shell::Services>()
            .and_then(|s| s.library.clone())
            .filter(|_| !dr_shell::release::is_releasing(cx));
        let sub = lib.as_ref().map(|lib| watch(lib, cx));
        cx.set_global(Previews {
            lib,
            _sub: sub,
            ..Default::default()
        });
    }
    cx.global_mut::<Previews>()
}

/// What the library says has changed under a preview.
enum Stale {
    Words(String),
    /// A file of this asset went or came back.
    File(String),
    /// This asset has a row that is new, or another: its first file here, or
    /// one that was not there.
    Row(String),
}

/// A note's words are read again when its prose changes, a thumbnail is made
/// again when a file of its asset went, came back, or is new here.
fn watch(lib: &Library, cx: &mut App) -> dr_workspace::events::Subscription {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Stale>();
    let sub = lib.subscribe(move |e| match e {
        WsEvent::Prose(p) => {
            let doc = p.doc.to_string();
            if let Some(id) = doc.strip_prefix("material:") {
                let _ = tx.unbounded_send(Stale::Words(id.to_owned()));
            }
        }
        WsEvent::Local(c) if c.table == dr_store::asset::FILE_TABLE => {
            let _ = tx.unbounded_send(Stale::File(c.key.clone()));
        }
        WsEvent::Local(c) if c.table == "asset" => {
            let _ = tx.unbounded_send(Stale::Row(c.key.clone()));
        }
        _ => {}
    });
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while let Some(first) = rx.next().await {
            let mut ids = vec![first];
            while let Ok(more) = rx.try_recv() {
                ids.push(more);
            }
            cx.update(|cx| {
                if cx.has_global::<Previews>() {
                    let p = cx.global_mut::<Previews>();
                    for id in ids {
                        match id {
                            Stale::Words(id) => {
                                p.words.remove(&id);
                            }
                            Stale::File(id) => {
                                p.stale.insert(id);
                            }
                            // Making a thumbnail may write a row itself.
                            Stale::Row(id) => {
                                if !matches!(p.thumbs.get(&id), Some(Slot::Ready(_))) {
                                    p.stale.insert(id);
                                }
                            }
                        }
                    }
                }
                cx.refresh_windows();
            });
        }
    })
    .detach();
    sub
}

/// Forgets every preview (a library swapped under the app).
pub fn forget(cx: &mut App) {
    if cx.has_global::<Previews>() {
        cx.remove_global::<Previews>();
    }
}

/// The cache follows the shell's library: it lets go when the library is
/// released (the swap fails while anything still holds it, `progress.md`
/// M35) and reads the new one when it is asked next.
pub(crate) fn follow_releases(cx: &mut App) {
    dr_shell::release::before_release(cx, |cx| {
        forget(cx);
        futures::future::ready(Ok(())).boxed_local()
    });
    dr_shell::release::after_release(cx, forget);
}

/// `asset`'s thumbnail, if it is made; asks for it if not.
pub fn thumbnail(asset: &str, kind: MediaKind, cx: &mut App) -> Option<Picture> {
    let p = previews(cx);
    // The one there is stays until the new one is made.
    let shown = match p.thumbs.get(asset) {
        Some(Slot::Ready(pic)) => Some(pic.clone()),
        _ => None,
    };
    let stale = p.stale.remove(asset);
    if p.thumbs.contains_key(asset) && !stale {
        return shown;
    }
    let Some(lib) = p.lib.clone() else {
        return shown;
    };
    if shown.is_none() {
        p.thumbs.insert(asset.to_owned(), Slot::Loading);
    }
    let look = p.looks.entry(asset.to_owned()).or_default();
    *look += 1;
    let look = *look;
    let id = asset.to_owned();
    let task = cx.background_executor().spawn(async move {
        match make_thumbnail(&lib, &id, kind) {
            Some(pic) => Slot::Ready(pic),
            None if gone(&lib, &id) => Slot::Gone,
            None => Slot::Missing,
        }
    });
    let asset = asset.to_owned();
    cx.spawn(async move |cx| {
        let made = task.await;
        cx.update(|cx| {
            if cx.has_global::<Previews>() {
                let p = cx.global_mut::<Previews>();
                if p.looks.get(&asset) == Some(&look) {
                    p.thumbs.insert(asset, made);
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
    shown
}

/// Whether `asset`'s thumbnail could not be made because its file is no
/// longer on the disk.
pub fn is_gone(asset: &str, cx: &App) -> bool {
    cx.try_global::<Previews>()
        .is_some_and(|p| matches!(p.thumbs.get(asset), Some(Slot::Gone)))
}

fn gone(lib: &Library, asset: &str) -> bool {
    let source = lib.library().asset(asset, dr_store::asset::Variant::Source);
    matches!(source, Ok(Some(source)) if !source.path.exists())
}

fn make_thumbnail(lib: &Library, asset: &str, kind: MediaKind) -> Option<Picture> {
    let store = lib.library();
    store.asset_shown(asset);
    if kind == MediaKind::Image {
        // A HEIC, HEIF or AVIF that came without copies (from 0.1, or synced
        // from a device that could not make them) gets them now, kept for
        // every other view; nothing for any other image.
        if let Err(e) = crate::import::make_missing_copies(store, asset) {
            log::info!("material: {asset}: no display copy or thumbnail: {e}");
        }
    }
    let thumb = store
        .asset(asset, dr_store::asset::Variant::Thumbnail)
        .ok()
        .flatten()
        .filter(|record| record.path.exists());
    if let Some(record) = thumb {
        let bytes = std::fs::read(&record.path).ok()?;
        return media::decode_thumbnail(&bytes, SIDE).ok();
    }
    match kind {
        MediaKind::Image => {
            let path = media::thumbnail_source(store, asset)?;
            let bytes = std::fs::read(path).ok()?;
            media::decode_thumbnail(&bytes, SIDE).ok()
        }
        MediaKind::Pdf => {
            let bytes = media::read_pdf(store, asset).ok()?;
            let doc = PdfDoc::open(bytes).ok()?;
            let (w, h) = doc.pages[0];
            doc.render(0, SIDE as f32 / w.max(h).max(1.0)).ok()
        }
    }
}

/// A note's first words (`None` while they are read, or without a
/// library); empty for an empty note.
pub fn first_words(material: &str, cx: &mut App) -> Option<String> {
    let p = previews(cx);
    match p.words.get(material) {
        Some(Slot::Ready(w)) => return Some(w.clone()),
        Some(_) => return None,
        None => {}
    }
    let lib = p.lib.clone()?;
    p.words.insert(material.to_owned(), Slot::Loading);
    let id = material.to_owned();
    let task = cx
        .background_executor()
        .spawn(async move { read_words(&lib, &id) });
    let material = material.to_owned();
    cx.spawn(async move |cx| {
        let words = task.await;
        cx.update(|cx| {
            if cx.has_global::<Previews>() {
                let p = cx.global_mut::<Previews>();
                p.words.insert(
                    material,
                    match words {
                        Some(w) => Slot::Ready(w),
                        None => Slot::Missing,
                    },
                );
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

fn read_words(lib: &Library, material: &str) -> Option<String> {
    let read = lib
        .call(
            &Actor::User,
            "prose.read",
            json!({ "doc": format!("material:{material}") }),
        )
        .ok()?;
    let mut words = String::new();
    for p in read["output"]["paragraphs"].as_array()? {
        let text = p["text"].as_str().unwrap_or_default().trim();
        if text.is_empty() {
            continue;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(text);
        if words.chars().count() >= WORDS {
            break;
        }
    }
    Some(clip(&words, WORDS))
}

/// `asset`'s PDF page count, read once off the main thread and cached.
pub fn pdf_pages(asset: &str, cx: &mut App) -> Option<usize> {
    let p = previews(cx);
    match p.pages.get(asset) {
        Some(Slot::Ready(count)) => return Some(*count),
        Some(_) => return None,
        None => {}
    }
    let lib = p.lib.clone()?;
    p.pages.insert(asset.to_owned(), Slot::Loading);
    let id = asset.to_owned();
    let task = cx.background_executor().spawn(async move {
        let bytes = media::read_pdf(lib.library(), &id).ok()?;
        let doc = PdfDoc::open(bytes).ok()?;
        Some(doc.pages.len())
    });
    let asset = asset.to_owned();
    cx.spawn(async move |cx| {
        let made = task.await;
        cx.update(|cx| {
            if cx.has_global::<Previews>() {
                let p = cx.global_mut::<Previews>();
                p.pages.insert(
                    asset,
                    match made {
                        Some(n) => Slot::Ready(n),
                        None => Slot::Missing,
                    },
                );
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

/// Human-readable file size (`680 KB`, `2.4 MB`).
pub fn format_bytes(size: i64) -> String {
    let bytes = size.max(0) as f64;
    if bytes < 1024.0 {
        format!("{} B", size.max(0))
    } else if bytes < 1024.0 * 1024.0 {
        let kb = bytes / 1024.0;
        if kb >= 10.0 {
            format!("{:.0} KB", kb)
        } else {
            format!("{:.1} KB", kb)
        }
    } else {
        format!("{:.1} MB", bytes / (1024.0 * 1024.0))
    }
}

/// At most `n` characters, whitespace runs as one space.
pub fn clip(text: &str, n: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_clipped_and_spaced() {
        assert_eq!(clip("  潮水\n\n退了   以后 ", 80), "潮水 退了 以后");
        assert_eq!(clip("一二三四五", 3), "一二三");
    }
}
