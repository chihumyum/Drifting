//! Asset files and rows: import protocol, variants, removal, garbage.

mod common;

use std::fs;
use std::path::Path;

use common::*;
use dr_store::StoreError;
use dr_store::asset::{
    AssetHold, Derived, ImageDeriver, MAX_COPY_BYTES, MAX_SYNC_BYTES, SourceImport, Variant,
    VariantBytes,
};

fn source<'a>(book: &'a str, asset: &'a str, path: &'a Path, limit: u64) -> SourceImport<'a> {
    SourceImport {
        book_id: book,
        asset_id: asset,
        source: path,
        mime: "image/png",
        ext: "PNG",
        dimensions: Some((4, 3)),
        limit,
    }
}

struct FakeDeriver;

impl ImageDeriver for FakeDeriver {
    fn derive(&self, source: &Path, mime: &str) -> Result<Derived, String> {
        assert_eq!(mime, "image/png");
        let bytes = fs::read(source).map_err(|e| e.to_string())?;
        let jpeg = |n: usize, w, h| VariantBytes {
            bytes: bytes.iter().cycle().take(n).copied().collect(),
            mime: "image/jpeg".into(),
            ext: "jpg".into(),
            width: w,
            height: h,
        };
        Ok(Derived {
            display: jpeg(64, 4, 3),
            thumbnail: jpeg(16, 2, 1),
        })
    }
}

#[test]
fn import_variants_remove_and_collect() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portrait.png");
    fs::write(&file, b"synthetic image bytes").unwrap();
    let lib = open(&dir.path().join("lib"));
    let assets = lib.paths().assets.clone();

    let r = lib
        .import_asset(&source("book-1", "asset-1", &file, 1024))
        .unwrap();
    assert_eq!(r.size, 21);
    assert_eq!(r.ext, "png");
    assert_eq!(r.path, assets.join("book-1/asset-1/source.png"));
    assert_eq!(
        r.sha256,
        "9d714b0153c5204b5503770a41d5800ed8ba4e24da1a9429b6654397075031b6"
    );
    assert!(
        !assets.join("book-1/asset-1/.importing").exists(),
        "marker cleared"
    );
    assert!(
        lib.import_asset(&source("book-1", "asset-1", &file, 1024))
            .is_err(),
        "sources are immutable"
    );
    assert!(
        matches!(
            lib.import_asset(&source("book-1", "asset-2", &file, 4)),
            Err(StoreError::Asset(_))
        ),
        "size cap"
    );
    assert!(
        !assets.join("book-1/asset-2").exists(),
        "a failed import leaves nothing"
    );
    // Ids are sanitized the 0.1 way, so they always stay inside the store.
    let escaped = lib.import_asset(&source("../x", "a", &file, 1024)).unwrap();
    assert_eq!(escaped.path, assets.join("_.._x/a/source.png"));
    lib.remove_asset("a").unwrap();
    let mut bad_ext = source("book-1", "asset-3", &file, 1024);
    bad_ext.ext = "p/g";
    assert!(lib.import_asset(&bad_ext).is_err());

    // Variants.
    let (display, thumb) = lib.derive_variants("asset-1", &FakeDeriver).unwrap();
    assert_eq!(display.path, assets.join("book-1/asset-1/display.jpg"));
    assert_eq!(thumb.path, assets.join("book-1/asset-1/thumbnail.jpg"));
    assert_eq!(fs::read(&thumb.path).unwrap().len(), 16);
    assert_eq!(
        lib.asset("asset-1", Variant::Thumbnail).unwrap().unwrap(),
        thumb
    );
    assert!(
        lib.put_variant(
            "asset-1",
            Variant::Source,
            &VariantBytes {
                bytes: vec![1],
                mime: "image/png".into(),
                ext: "png".into(),
                width: 1,
                height: 1
            }
        )
        .is_err()
    );
    assert_eq!(lib.assets_of_book("book-1").unwrap().len(), 3);
    assert_eq!(
        lib.find_asset_by_sha256("book-1", &r.sha256)
            .unwrap()
            .unwrap()
            .asset_id,
        "asset-1"
    );

    // An import another (dead) process left behind is collected; a
    // directory without a marker is never collected (0.1 semantics).
    fs::create_dir_all(assets.join("book-1/orphan")).unwrap();
    fs::write(
        assets.join("book-1/orphan/.drifting-import-v1"),
        b"another-session",
    )
    .unwrap();
    fs::write(assets.join("book-1/orphan/source.pdf"), b"x").unwrap();
    fs::create_dir_all(assets.join("book-1/unmarked")).unwrap();
    fs::write(assets.join("book-1/unmarked/source.png"), b"x").unwrap();
    let g = lib.collect_asset_garbage().unwrap();
    assert_eq!((g.removed_orphans, g.cleared_committed_markers), (1, 0));
    assert!(!assets.join("book-1/orphan").exists());
    assert!(assets.join("book-1/unmarked/source.png").exists());
    assert!(assets.join("book-1/asset-1/source.png").exists());

    // Upload state.
    assert_eq!(lib.assets_pending_upload().unwrap().len(), 3);
    assert!(lib.mark_asset_uploaded("asset-1", Variant::Source).unwrap());
    assert_eq!(lib.assets_pending_upload().unwrap().len(), 2);
    assert!(
        lib.asset("asset-1", Variant::Source)
            .unwrap()
            .unwrap()
            .uploaded_ms
            .is_some()
    );

    assert!(lib.remove_asset("asset-1").unwrap());
    assert!(!assets.join("book-1/asset-1").exists());
    assert!(lib.asset("asset-1", Variant::Source).unwrap().is_none());
    assert!(!lib.remove_asset("asset-1").unwrap());
}

/// Purging one book's file never deletes bytes another book stored under the
/// same id (`kernel-v5.md` §6 素材库; the store used to delete by id alone).
#[test]
fn removing_a_books_asset_leaves_another_books_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("map.png");
    fs::write(&file, b"synthetic map bytes").unwrap();
    let lib = open(&dir.path().join("lib"));
    let assets = lib.paths().assets.clone();
    lib.import_asset(&source("book-a", "asset-shared", &file, 1024))
        .unwrap();
    assert!(!lib.remove_book_asset("book-b", "asset-shared").unwrap());
    assert!(assets.join("book-a/asset-shared/source.png").exists());
    assert!(
        lib.asset("asset-shared", Variant::Source)
            .unwrap()
            .is_some_and(|r| r.book_id == "book-a")
    );
    assert!(!lib.remove_book_asset("book-a", "asset-missing").unwrap());
    assert!(lib.remove_book_asset("book-a", "asset-shared").unwrap());
    assert!(!assets.join("book-a/asset-shared").exists());
    assert!(
        lib.asset("asset-shared", Variant::Source)
            .unwrap()
            .is_none()
    );
}

/// The longest ids the store takes (128 characters each) put an asset's
/// files past Windows' MAX_PATH; importing, adding a variant and removing
/// (whose tombstone rename is Windows' durability barrier) all reach them.
#[test]
fn the_longest_ids_import_take_variants_and_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("long.png");
    fs::write(&file, b"synthetic long bytes").unwrap();
    let lib = open(&dir.path().join("lib"));
    let assets = lib.paths().assets.clone();
    let (book, asset) = ("b".repeat(128), "a".repeat(128));
    let mut long = source(&book, &asset, &file, 1024);
    long.ext = "abcdefghijklmnop";
    let r = lib.import_asset(&long).unwrap();
    assert_eq!(
        r.path,
        assets
            .join(&book)
            .join(&asset)
            .join("source.abcdefghijklmnop")
    );
    assert!(r.path.as_os_str().len() > 300);
    assert_eq!(fs::read(&r.path).unwrap(), b"synthetic long bytes");
    let thumb = lib
        .put_variant(
            &asset,
            Variant::Thumbnail,
            &VariantBytes {
                bytes: vec![1, 2, 3],
                mime: "image/jpeg".into(),
                ext: "abcdefghijklmnop".into(),
                width: 1,
                height: 1,
            },
        )
        .unwrap();
    assert_eq!(fs::read(&thumb.path).unwrap(), [1, 2, 3]);
    assert!(lib.remove_asset(&asset).unwrap());
    assert!(!assets.join(&book).join(&asset).exists());
    assert!(lib.asset(&asset, Variant::Source).unwrap().is_none());
}

#[test]
fn imports_follow_the_marker_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scan.pdf");
    fs::write(&file, b"%PDF synthetic").unwrap();
    let lib = open(&dir.path().join("lib"));
    let assets = lib.paths().assets.clone();

    // Begin: directory and marker exist, no row yet.
    let mut import = lib.begin_asset_import("book/1", "asset 1").unwrap();
    let asset_dir = import.dir().to_path_buf();
    assert_eq!(asset_dir, assets.join("book_1/asset_1"), "0.1 sanitizing");
    assert!(asset_dir.join(".drifting-import-v1").exists());
    import
        .copy_variant(Variant::Source, &file, "application/pdf", "pdf", None, 1024)
        .unwrap();
    import
        .write_variant(
            Variant::Thumbnail,
            &VariantBytes {
                bytes: vec![1, 2, 3],
                mime: "image/jpeg".into(),
                ext: "jpg".into(),
                width: 2,
                height: 2,
            },
        )
        .unwrap();
    // This process's import in flight survives garbage collection.
    lib.collect_asset_garbage().unwrap();
    assert!(asset_dir.join("source.pdf").exists());
    assert!(lib.asset("asset 1", Variant::Source).unwrap().is_none());
    let records = import.commit().unwrap();
    assert_eq!(records.len(), 2);
    assert!(
        !asset_dir.join(".drifting-import-v1").exists(),
        "marker cleared after the rows"
    );
    assert_eq!(lib.assets_of_book("book/1").unwrap().len(), 2);

    // An abandoned import leaves nothing.
    let pending = lib.begin_asset_import("book/1", "asset-2").unwrap();
    let pending_dir = pending.dir().to_path_buf();
    pending.abandon().unwrap();
    assert!(!pending_dir.exists());

    // An import without a source cannot commit.
    let pending = lib.begin_asset_import("book/1", "asset-3").unwrap();
    assert!(pending.commit().is_err());
}

/// Before 2026-12-25 a missing file stopped every upload after it, and a file
/// between the two limits was retried for ever.
#[test]
fn an_attachment_that_cannot_be_sent_holds_up_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("photo.png");
    fs::write(&file, b"synthetic photo bytes").unwrap();
    let lib = open(&dir.path().join("lib"));
    for id in ["gone", "sent", "whole"] {
        lib.import_asset(&source("book-1", id, &file, 1024))
            .unwrap();
        lib.derive_variants(id, &FakeDeriver).unwrap();
    }
    for v in [Variant::Source, Variant::Display, Variant::Thumbnail] {
        lib.mark_asset_uploaded("sent", v).unwrap();
    }
    // A sparse file: over the sync limit, nothing written.
    let video = dir.path().join("scan.pdf");
    fs::File::create(&video)
        .unwrap()
        .set_len(MAX_SYNC_BYTES + 1)
        .unwrap();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    lib.set_asset_gate(Some(std::sync::Arc::new(move |_, _, _| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    })));
    lib.import_asset(&SourceImport {
        dimensions: None,
        mime: "application/pdf",
        ext: "pdf",
        ..source("book-1", "large", &video, MAX_COPY_BYTES)
    })
    .unwrap();
    assert_eq!(
        asked.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "what never syncs takes no hosted storage"
    );

    let assets = lib.paths().assets.clone();
    let lost = [
        assets.join("book-1/gone/source.png"),
        assets.join("book-1/sent/source.png"),
    ];
    for path in &lost {
        fs::remove_file(path).unwrap();
    }
    // A file cut short is no better than none.
    fs::write(assets.join("book-1/whole/thumbnail.jpg"), b"cut").unwrap();

    let pending = |lib: &dr_store::Library| -> Vec<String> {
        lib.assets_pending_upload()
            .unwrap()
            .into_iter()
            .map(|a| format!("{}/{}", a.asset_id, a.variant.as_str()))
            .collect()
    };
    let held = |lib: &dr_store::Library| -> Vec<(String, AssetHold)> {
        lib.assets_held_back()
            .unwrap()
            .into_iter()
            .map(|h| {
                let r = h.record;
                (format!("{}/{}", r.asset_id, r.variant.as_str()), h.hold)
            })
            .collect()
    };
    assert_eq!(pending(&lib), ["whole/display", "whole/source"]);
    assert_eq!(
        held(&lib),
        [
            ("gone/display".to_owned(), AssetHold::MissingFile),
            ("gone/source".to_owned(), AssetHold::MissingFile),
            ("gone/thumbnail".to_owned(), AssetHold::MissingFile),
            ("large/source".to_owned(), AssetHold::TooLarge),
            ("whole/thumbnail".to_owned(), AssetHold::MissingFile),
        ]
    );
    let missing: Vec<String> = lib
        .assets_missing_files()
        .unwrap()
        .into_iter()
        .map(|a| format!("{}/{}", a.asset_id, a.variant.as_str()))
        .collect();
    assert_eq!(missing, ["gone/source", "sent/source", "whole/thumbnail"]);

    // Found again: only the very file that was recorded.
    let other = dir.path().join("other.png");
    fs::write(&other, b"synthetic other bytes").unwrap();
    assert!(matches!(
        lib.restore_asset_file("gone", Variant::Source, &other),
        Err(StoreError::Asset(_))
    ));
    fs::remove_dir_all(assets.join("book-1/sent")).unwrap();
    for id in ["gone", "sent"] {
        let back = lib.restore_asset_file(id, Variant::Source, &file).unwrap();
        assert_eq!(fs::read(&back.path).unwrap(), b"synthetic photo bytes");
    }
    assert_eq!(
        pending(&lib),
        [
            "gone/display",
            "gone/source",
            "gone/thumbnail",
            "whole/display",
            "whole/source"
        ]
    );
}
