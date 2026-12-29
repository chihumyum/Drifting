//! Whole-library backups: export while open, check and stage, replace with a
//! pre-restore backup first, a new epoch, the asset files only the replaced
//! library used cleared; bad, old and newer backups refused with nothing
//! changed.

mod common;

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use common::*;
use dr_store::asset::{SourceImport, Variant};
use dr_store::backup::{self, StagedBackup};
use dr_store::{Library, MIGRATIONS, Migration, OpenDoc, Origin, StoreError};

fn source<'a>(book: &'a str, asset: &'a str, path: &'a Path) -> SourceImport<'a> {
    SourceImport {
        book_id: book,
        asset_id: asset,
        source: path,
        mime: "image/png",
        ext: "png",
        dimensions: Some((4, 3)),
        limit: 1024,
    }
}

fn create_in(lib: &Library, doc_id: &str, book: &str, text: &str) {
    let h = lib
        .open_doc(
            doc_id,
            OpenDoc::CreateIfMissing {
                kind: "node",
                book_id: Some(book),
                genesis: &genesis,
            },
        )
        .unwrap();
    insert(&h, Origin::User, 0, text);
    h.close();
}

fn body(lib: &Library, doc_id: &str) -> String {
    text(&lib.load_copy(doc_id).unwrap())
}

fn code(e: StoreError) -> &'static str {
    match e {
        StoreError::Backup { code, .. } => code,
        other => panic!("not a backup error: {other}"),
    }
}

/// The library's files, for "nothing changed".
fn fingerprint(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if !p.ends_with("library.lock") {
                out.push((p.strip_prefix(root).unwrap().to_path_buf(), sha256_file(&p)));
            }
        }
    }
    out.sort();
    out
}

/// Copy `package` to `out`, changing entries with `f` (None drops one) and
/// adding `extra`.
fn rewrite(
    package: &Path,
    out: &Path,
    f: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>,
    extra: Option<(&str, &[u8])>,
) {
    let mut archive = zip::ZipArchive::new(fs::File::open(package).unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(out).unwrap());
    for i in 0..archive.len() {
        let mut e = archive.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut bytes = Vec::new();
        e.read_to_end(&mut bytes).unwrap();
        if let Some(bytes) = f(&name, bytes) {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&bytes).unwrap();
        }
    }
    if let Some((name, bytes)) = extra {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn a_backup_puts_the_library_back_as_it_was_and_the_restore_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "第一章原文");
    create_in(&lib, "node:b", "book-2", "另一本书");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    lib.local_set("ws", "recent", "[1]", None).unwrap();
    create_in(&lib, "node:gone", "book-1", "删掉的");
    lib.purge_doc("node:gone").unwrap();
    let epoch_before = lib.epoch();

    let package = files.path().join("Drifting.drifting");
    let names = HashMap::from([("book-1".to_string(), "甲书".to_string())]);
    let exported = lib.export_backup(&package, &names).unwrap();
    assert_eq!(exported.documents, 2);
    let books: Vec<(String, Option<String>, u64)> = exported
        .books
        .iter()
        .map(|b| (b.id.clone(), b.name.clone(), b.documents))
        .collect();
    assert_eq!(
        books,
        [
            ("book-1".to_string(), Some("甲书".to_string()), 1),
            ("book-2".to_string(), None, 1)
        ]
    );
    assert_eq!((exported.asset_files, exported.missing_assets), (1, 0));
    assert_eq!(
        exported.package_bytes,
        fs::metadata(&package).unwrap().len()
    );
    // Nothing is left behind in the library.
    assert!(!root.join("export-staging").exists());

    // The author carries on after the backup.
    let h = lib.open_doc("node:a", OpenDoc::Existing).unwrap();
    insert(&h, Origin::User, 0, "后来写的");
    h.close();
    create_in(&lib, "node:c", "book-1", "备份以后的新章");
    let png2 = files.path().join("b.png");
    fs::write(&png2, b"\x89PNG two").unwrap();
    lib.import_asset(&source("book-1", "asset-2", &png2))
        .unwrap();
    let after_backup = body(&lib, "node:a");

    // Checked while the library is open; replacing needs it closed.
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    let mut want = exported.clone();
    want.package_bytes = staged.summary().package_bytes;
    assert_eq!(*staged.summary(), want);
    assert!(Library::restore_staged(&root, &staged, options()).is_err());
    lib.close().unwrap();
    let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
    drop(staged);
    assert!(!root.join("restore-staging").exists());

    assert_eq!(body(&lib, "node:a"), "第一章原文\n");
    assert_eq!(body(&lib, "node:b"), "另一本书\n");
    assert_eq!(lib.doc_info("node:c").unwrap(), None);
    assert_eq!(
        lib.local_get("ws", "recent").unwrap().as_deref(),
        Some("[1]")
    );
    assert!(lib.purged("node:gone").unwrap().is_some());
    assert_ne!(
        lib.epoch(),
        epoch_before,
        "a restored library starts a new epoch"
    );
    let a1 = lib.asset("asset-1", Variant::Source).unwrap().unwrap();
    assert_eq!(fs::read(&a1.path).unwrap(), b"\x89PNG one");
    // The later one's file went into the copy saved before the restore; this
    // library has no row of it, and it is not left lying in its folder.
    assert_eq!(lib.asset("asset-2", Variant::Source).unwrap(), None);
    assert!(!root.join("assets/book-1/asset-2").exists());
    // The library keeps working.
    let h = lib.open_doc("node:a", OpenDoc::Existing).unwrap();
    insert(&h, Origin::User, 0, "恢复后");
    h.close();

    // The library as it was before the restore was saved, and restoring it
    // takes the restore back.
    let pre = outcome.pre_restore.unwrap();
    assert_eq!(
        Library::pre_restore_backups(&root).unwrap(),
        std::slice::from_ref(&pre)
    );
    let staged = backup::stage(&root, &pre, VERSION).unwrap();
    assert_eq!(staged.summary().documents, 3);
    lib.close().unwrap();
    let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert_eq!(body(&lib, "node:a"), after_backup);
    assert_eq!(body(&lib, "node:c"), "备份以后的新章\n");
    let a2 = lib.asset("asset-2", Variant::Source).unwrap().unwrap();
    assert_eq!(fs::read(&a2.path).unwrap(), b"\x89PNG two");
    assert_eq!(Library::pre_restore_backups(&root).unwrap().len(), 2);
    assert!(outcome.pre_restore.is_some());
    lib.close().unwrap();
}

#[test]
fn bad_old_and_newer_backups_are_refused_and_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "原文");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let good = files.path().join("good.drifting");
    lib.export_backup(&good, &HashMap::new()).unwrap();
    lib.close().unwrap();
    let before = fingerprint(&root);

    let refused = |package: &Path| -> &'static str {
        let e = backup::stage(&root, package, VERSION).unwrap_err();
        assert!(!root.join("restore-staging").exists());
        code(e)
    };
    let path = |name: &str| files.path().join(name);

    fs::write(path("noise.drifting"), b"not a zip at all").unwrap();
    assert_eq!(refused(&path("noise.drifting")), backup::INVALID);

    let with_manifest = |name: &str, json: &str| {
        let json = json.to_string();
        rewrite(
            &good,
            &path(name),
            move |n, b| {
                Some(if n == "manifest.json" {
                    json.clone().into_bytes()
                } else {
                    b
                })
            },
            None,
        );
        path(name)
    };
    let v1 = with_manifest(
        "v1.drifting",
        r#"{"format":"drifting-library-backup","formatVersion":1,"projects":[]}"#,
    );
    assert_eq!(refused(&v1), backup::LEGACY);
    let v3 = with_manifest(
        "v3.drifting",
        r#"{"format":"drifting-library-backup","formatVersion":3}"#,
    );
    assert_eq!(refused(&v3), backup::NEWER);
    let other = with_manifest("other.drifting", r#"{"format":"x","formatVersion":2}"#);
    assert_eq!(refused(&other), backup::INVALID);

    // An asset file changed after the backup was written.
    rewrite(
        &good,
        &path("flipped.drifting"),
        |n, mut b| {
            if n.starts_with("assets/") {
                b[0] ^= 1;
            }
            Some(b)
        },
        None,
    );
    assert_eq!(refused(&path("flipped.drifting")), backup::INVALID);
    // A file the manifest does not list, and one it lists but is missing.
    rewrite(
        &good,
        &path("extra.drifting"),
        |_, b| Some(b),
        Some(("notes.txt", b"x")),
    );
    assert_eq!(refused(&path("extra.drifting")), backup::INVALID);
    rewrite(
        &good,
        &path("short.drifting"),
        |n, b| (!n.starts_with("assets/")).then_some(b),
        None,
    );
    assert_eq!(refused(&path("short.drifting")), backup::INVALID);

    // A library a newer build has migrated: saved there, refused here.
    let newer_root = dir.path().join("newer");
    let later: Vec<Migration> = MIGRATIONS
        .iter()
        .copied()
        .chain([Migration {
            name: "9999_later",
            sql: "CREATE TABLE later_build (x INTEGER) STRICT;",
        }])
        .collect();
    let newer = Library::open_with_migrations(&newer_root, options(), &later).unwrap();
    create_in(&newer, "node:n", "book-1", "新版");
    newer
        .export_backup(&path("newer.drifting"), &HashMap::new())
        .unwrap();
    newer.close().unwrap();
    assert_eq!(refused(&path("newer.drifting")), backup::NEWER);

    assert_eq!(fingerprint(&root), before, "the library is untouched");
    let lib = open(&root);
    assert_eq!(body(&lib, "node:a"), "原文\n");
    lib.close().unwrap();
}

/// A backup from an older build is upgraded while it is staged, so a
/// migration that fails would fail before the library is touched.
#[test]
fn an_older_backup_is_upgraded_while_staged() {
    let dir = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let old_root = dir.path().join("old");
    let before_local_state = MIGRATIONS
        .iter()
        .position(|m| m.name == "0004_local_state")
        .unwrap();
    {
        // Written by this build, then taken back to the older schema: the
        // later migrations only add tables and an index (and move one
        // setting).
        let lib = open(&old_root);
        create_in(&lib, "node:a", "book-1", "旧版写的");
        lib.close().unwrap();
        let conn = rusqlite::Connection::open(old_root.join("library.sqlite")).unwrap();
        conn.execute_batch(
            "DROP TABLE agent_event; DROP TABLE agent_session; DROP TABLE local_book;
             DROP TABLE local_state; DROP TABLE purged_doc; DROP INDEX reference_by_book;
             DROP TABLE sync_quarantine; DROP TABLE purged_book; DROP TABLE purged_asset;
             INSERT INTO library_meta (key, value) VALUES ('ws.recent', '[7]');",
        )
        .unwrap();
        conn.execute(
            "DELETE FROM schema_migration WHERE version >= ?1",
            [before_local_state as i64],
        )
        .unwrap();
    }
    let old =
        Library::open_with_migrations(&old_root, options(), &MIGRATIONS[..before_local_state])
            .unwrap();
    let package = files.path().join("old.drifting");
    old.export_backup(&package, &HashMap::new()).unwrap();
    old.close().unwrap();

    let root = dir.path().join("library");
    let lib = open(&root);
    create_in(&lib, "node:z", "book-9", "现在的");
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    assert_eq!(
        staged.summary().upgraded_migrations,
        MIGRATIONS.len() - before_local_state
    );
    lib.close().unwrap();
    let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert_eq!(body(&lib, "node:a"), "旧版写的\n");
    assert_eq!(
        lib.local_get("ws", "recent").unwrap().as_deref(),
        Some("[7]")
    );
    assert_eq!(lib.doc_info("node:z").unwrap(), None);
    assert!(lib.agent_sessions(None).unwrap().is_empty());
    lib.close().unwrap();
}

/// A failure before the database is replaced leaves the library exactly as
/// it was (its pre-restore backup aside); a library whose database cannot
/// be read at all can still be restored, and is kept as a raw copy.
#[test]
fn a_failed_restore_leaves_the_library_and_a_broken_one_can_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "备份里的");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let package = files.path().join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    let h = lib.open_doc("node:a", OpenDoc::Existing).unwrap();
    insert(&h, Origin::User, 0, "现在的");
    h.close();
    lib.remove_asset("asset-1").unwrap();
    let staged: StagedBackup = backup::stage(&root, &package, VERSION).unwrap();
    lib.close().unwrap();

    // Something is in the way of an asset file the backup brings back.
    let blocker = root.join("assets/book-1/asset-1/source.png");
    fs::create_dir_all(&blocker).unwrap();
    let db_before = sha256_file(&root.join("library.sqlite"));
    assert!(Library::restore_staged(&root, &staged, options()).is_err());
    assert_eq!(sha256_file(&root.join("library.sqlite")), db_before);
    let lib = open(&root);
    assert_eq!(body(&lib, "node:a"), "现在的备份里的\n");
    lib.close().unwrap();
    fs::remove_dir(&blocker).unwrap();

    // The current database is unreadable: restoring still works.
    fs::write(root.join("library.sqlite"), b"garbage, not a database").unwrap();
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
    let raw = outcome.pre_restore.unwrap();
    assert_eq!(raw.extension().and_then(|e| e.to_str()), Some("sqlite"));
    assert_eq!(fs::read(&raw).unwrap(), b"garbage, not a database");
    assert_eq!(body(&lib, "node:a"), "备份里的\n");
    assert!(lib.asset("asset-1", Variant::Source).unwrap().is_some());
    lib.close().unwrap();
}

#[test]
fn only_the_newest_pre_restore_backups_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "一");
    let package = files.path().join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    lib.close().unwrap();
    let mut seen = Vec::new();
    for _ in 0..(backup::PRE_RESTORE_KEPT + 2) {
        let staged = backup::stage(&root, &package, VERSION).unwrap();
        let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
        lib.close().unwrap();
        seen.push(outcome.pre_restore.unwrap());
        // Names carry the millisecond.
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let kept = Library::pre_restore_backups(&root).unwrap();
    let mut want: Vec<PathBuf> = seen
        .iter()
        .rev()
        .take(backup::PRE_RESTORE_KEPT)
        .cloned()
        .collect();
    want.sort();
    want.reverse();
    assert_eq!(kept, want);
}

/// A library with `asset-1` in the backup and `asset-2` imported after it,
/// closed, and that backup staged.
fn with_a_later_asset(dir: &Path) -> (PathBuf, StagedBackup) {
    let root = dir.join("library");
    let png = dir.join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "第一章");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let package = dir.join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    lib.import_asset(&source("book-1", "asset-2", &png))
        .unwrap();
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    lib.close().unwrap();
    (root, staged)
}

/// X-saf2-2: only what the replaced library alone used goes. A file no
/// library had a row of, and a folder with such a file in it, stay.
#[test]
fn a_restore_leaves_files_it_knows_nothing_of() {
    let dir = tempfile::tempdir().unwrap();
    let (root, staged) = with_a_later_asset(dir.path());
    let assets = root.join("assets/book-1");
    fs::create_dir_all(assets.join("asset-unknown")).unwrap();
    fs::write(assets.join("asset-unknown/source.png"), b"whose?").unwrap();
    fs::write(assets.join("asset-2/notes.txt"), b"by hand").unwrap();
    let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert!(assets.join("asset-1/source.png").is_file());
    assert!(assets.join("asset-unknown/source.png").is_file());
    assert!(assets.join("asset-2/source.png").is_file());
    assert!(assets.join("asset-2/notes.txt").is_file());
    lib.close().unwrap();
}

/// A library set aside, or the snapshot a migration left, holds no asset
/// files of its own: what it has rows of stays, and so does everything when
/// one of them cannot be read.
#[test]
fn a_restore_leaves_what_another_kept_copy_uses() {
    for readable in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (root, staged) = with_a_later_asset(dir.path());
        let aside = Library::set_aside(&root).unwrap();
        if !readable {
            fs::write(aside.join("library.sqlite"), b"not a database").unwrap();
        }
        let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
        assert_eq!(lib.asset("asset-2", Variant::Source).unwrap(), None);
        assert!(
            root.join("assets/book-1/asset-2/source.png").is_file(),
            "readable: {readable}"
        );
        lib.close().unwrap();
    }
}

/// The current library did not open, so what was saved of it is its database
/// alone: its asset files are nowhere else, and stay.
#[test]
fn a_restore_over_a_damaged_library_removes_no_asset_file() {
    let dir = tempfile::tempdir().unwrap();
    let (root, staged) = with_a_later_asset(dir.path());
    fs::write(root.join("library.sqlite"), b"garbage, not a database").unwrap();
    let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert!(root.join("assets/book-1/asset-2/source.png").is_file());
    lib.close().unwrap();
}

/// A new computer with no library yet: the backup becomes the library, and
/// there is nothing to save first.
#[test]
fn a_backup_restores_into_an_empty_folder() {
    let dir = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&dir.path().join("old"));
    create_in(&lib, "node:a", "book-1", "带过来的");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let package = files.path().join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    lib.close().unwrap();

    let root = dir.path().join("new");
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert_eq!(outcome.pre_restore, None);
    assert_eq!(body(&lib, "node:a"), "带过来的\n");
    let a1 = lib.asset("asset-1", Variant::Source).unwrap().unwrap();
    assert_eq!(fs::read(&a1.path).unwrap(), b"\x89PNG one");
    lib.close().unwrap();
}

/// Every report of `seen`, as (step, done, total); checks each step's
/// bytes only go up and end at its total.
fn steps(seen: &[backup::Progress]) -> Vec<backup::Step> {
    let mut out: Vec<backup::Step> = Vec::new();
    for (i, p) in seen.iter().enumerate() {
        assert!(p.done <= p.total || p.total == 0, "{p:?}");
        if out.last() != Some(&p.step) {
            out.push(p.step);
        } else {
            assert!(p.done >= seen[i - 1].done, "{p:?} after {:?}", seen[i - 1]);
        }
        let last_of_step = seen.get(i + 1).is_none_or(|n| n.step != p.step);
        if last_of_step {
            assert_eq!(p.done, p.total, "{p:?} ends its step");
        }
    }
    out
}

/// Progress for the backup dialog: each operation's steps in order, bytes
/// reported along the way (every MiB) and ending at the step's total.
#[test]
fn backups_report_their_progress_step_by_step() {
    use backup::Step::*;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    // An asset of 3 MiB, so the packing reports more than once.
    let big = files.path().join("big.png");
    let mut rng = common::synthetic::Rng::new(5);
    let bytes: Vec<u8> = (0..3 * 1024 * 1024).map(|_| rng.next_u64() as u8).collect();
    fs::write(&big, &bytes).unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "进度");
    lib.import_asset(&SourceImport {
        limit: 8 * 1024 * 1024,
        ..source("book-1", "asset-1", &big)
    })
    .unwrap();
    let package = files.path().join("b.drifting");
    let mut seen = Vec::new();
    lib.export_backup_with(&package, &HashMap::new(), &mut |p| {
        seen.push(*p);
        true
    })
    .unwrap();
    assert_eq!(steps(&seen), [Snapshot, Pack]);
    let pack: Vec<_> = seen.iter().filter(|p| p.step == Pack).collect();
    assert!(pack.len() >= 4, "{pack:?}");
    assert!(pack[0].total > bytes.len() as u64);

    let mut seen = Vec::new();
    let staged = backup::stage_with(&root, &package, VERSION, &mut |p| {
        seen.push(*p);
        true
    })
    .unwrap();
    assert_eq!(steps(&seen), [Extract, Verify]);
    assert!(seen[0].total > bytes.len() as u64);

    lib.close().unwrap();
    let mut seen = Vec::new();
    let (lib, _) = Library::restore_staged_with(&root, &staged, options(), &mut |p| {
        seen.push(*p);
        true
    })
    .unwrap();
    assert_eq!(steps(&seen), [SaveCurrent, CopyAssets, Replace]);
    let copy = seen.iter().find(|p| p.step == CopyAssets).unwrap();
    assert_eq!(copy.total, bytes.len() as u64);
    lib.close().unwrap();
}

/// Cancelling leaves nothing behind: no package, nothing staged, the
/// library as it was (and the staged backup still restorable); once the
/// database is being replaced, a restore no longer stops.
#[test]
fn a_cancelled_backup_leaves_nothing_behind() {
    use backup::Step::*;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "原文");
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let cancelled =
        |e: StoreError| matches!(e, StoreError::Backup { code, .. } if code == backup::CANCELLED);

    let out = files.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let package = out.join("b.drifting");
    let e = lib
        .export_backup_with(&package, &HashMap::new(), &mut |p| p.step != Pack)
        .unwrap_err();
    assert!(cancelled(e));
    assert_eq!(
        fs::read_dir(&out).unwrap().count(),
        0,
        "no package, no part file"
    );
    assert!(!root.join("export-staging").exists());

    lib.export_backup(&package, &HashMap::new()).unwrap();
    let e = backup::stage_with(&root, &package, VERSION, &mut |p| p.step != Verify).unwrap_err();
    assert!(cancelled(e));
    assert!(!root.join("restore-staging").exists());

    let h = lib.open_doc("node:a", OpenDoc::Existing).unwrap();
    insert(&h, Origin::User, 0, "后来");
    h.close();
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    lib.close().unwrap();
    let db = sha256_file(&root.join("library.sqlite"));
    let e = Library::restore_staged_with(&root, &staged, options(), &mut |p| p.step != CopyAssets)
        .err()
        .expect("cancelled");
    assert!(cancelled(e));
    assert_eq!(sha256_file(&root.join("library.sqlite")), db);
    // Asking to stop while the database is replaced changes nothing: it
    // finishes.
    let (lib, _) =
        Library::restore_staged_with(&root, &staged, options(), &mut |p| p.step != Replace)
            .unwrap();
    assert_eq!(body(&lib, "node:a"), "原文\n");
    lib.close().unwrap();
}

/// The App killed while it writes a backup, or while it saves the library
/// before a restore: what it was writing (each a copy of the whole library)
/// goes the next time the library opens. A backup staged by this process and
/// not restored yet stays.
#[test]
fn an_interrupted_backup_or_restore_leaves_no_copy_of_the_library() {
    use backup::Step::*;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let out = dir.path().join("out");
    let kept = dir.path().join("kept");
    fs::create_dir_all(&out).unwrap();
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "原文");
    let package = out.join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    let theirs = out.join(".notes.part");
    fs::write(&theirs, "作者自己的").unwrap();

    // What is on the disk in the middle of it, put back once it is over.
    let copy = |from: &Path, to: &Path| {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().map(|e| e.unwrap().path()) {
            if e.is_file() {
                fs::copy(&e, to.join(e.file_name().unwrap())).unwrap();
            }
        }
    };
    let staging = root.join("export-staging");
    lib.export_backup_with(&package, &HashMap::new(), &mut |p| {
        if p.step == Pack && p.done > 0 && !kept.exists() {
            copy(&staging, &kept.join("staging"));
            copy(&out, &kept.join("out"));
        }
        true
    })
    .unwrap();
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    lib.close().unwrap();
    let saved = root.join("safety-snapshots").join("pre-restore");
    let killed = Library::restore_staged_with(&root, &staged, options(), &mut |p| {
        if p.step == SaveCurrent && p.done > 0 && !kept.join("saved").exists() {
            copy(&saved, &kept.join("saved"));
        }
        p.step != CopyAssets
    });
    assert!(killed.is_err(), "stopped");
    copy(&kept.join("staging"), &staging);
    copy(&kept.join("out"), &out);
    copy(&kept.join("saved"), &saved);
    let old = root.join("restore-staging").join("0000000000001-left");
    fs::create_dir_all(&old).unwrap();
    let parts = |dir: &Path| {
        fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".part")
            })
            .count()
    };
    assert_eq!((parts(&out), parts(&saved)), (2, 1), "as a kill leaves it");

    let lib = open(&root);
    assert!(!staging.exists());
    assert_eq!((parts(&out), parts(&saved)), (1, 0));
    assert!(theirs.exists() && package.exists());
    assert!(!old.exists());
    lib.close().unwrap();
    let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert_eq!(body(&lib, "node:a"), "原文\n");
    lib.close().unwrap();
}

/// A Drifting 0.1 backup's manifest (its `library_backup.rs`, format
/// version 1) listing `files`: the database first, then the asset files.
fn v1_manifest(files: &[(&str, &[u8])]) -> String {
    use dr_store::digest::sha256_hex;
    let entry = |(path, bytes): &(&str, &[u8])| serde_json::json!({"path": path, "sha256": sha256_hex(bytes), "sizeBytes": bytes.len()});
    serde_json::json!({
        "format": "drifting-library-backup",
        "formatVersion": 1,
        "appVersion": "0.1.0-alpha.16",
        "createdAtMs": 1_765_000_000_000u64,
        "database": entry(&files[0]),
        "projects": [{"id": "01900000-0000-7000-8000-000000000001", "name": "阿Q正传"}],
        "assets": files[1..].iter().map(entry).collect::<Vec<_>>(),
        "missingAssets": 0
    })
    .to_string()
}

/// A package of `manifest` and `files`.
fn v1_package(out: &Path, files: &[(&str, &[u8])], manifest: &str) {
    let mut zip = zip::ZipWriter::new(fs::File::create(out).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("manifest.json", options).unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    for (path, bytes) in files {
        zip.start_file(*path, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

/// 2026-12-17 (0.1 的整库备份走 0.1 导入): a 0.1 backup is checked as 0.1
/// checked it and its database and asset files come out where the 0.1
/// import reads them; damaged, padded or not-0.1 packages are refused with
/// what was written left for the caller.
#[test]
fn a_01_backup_is_checked_and_extracted_for_the_01_import() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let database: &[u8] = b"SQLite format 3\0 a 0.1 library, as far as this test cares";
    let image: &[u8] = b"\x89PNG synthetic";
    let asset = "assets/01900000-0000-7000-8000-000000000001/a1/source.png";
    let files = [("library.sqlite", database), (asset, image)];
    v1_package(&path("old.drifting"), &files, &v1_manifest(&files));
    let before = fs::read(path("old.drifting")).unwrap();

    let out = path("out");
    let summary = backup::extract_legacy(
        &path("old.drifting"),
        &out.join("db/drifting-library.db"),
        &out.join("assets"),
        &mut |_| true,
    )
    .unwrap();
    assert_eq!(summary.projects, ["阿Q正传"]);
    assert_eq!(summary.app_version, "0.1.0-alpha.16");
    assert_eq!(summary.asset_files, 1);
    assert_eq!(
        fs::read(out.join("db/drifting-library.db")).unwrap(),
        database
    );
    assert_eq!(
        fs::read(out.join("assets/01900000-0000-7000-8000-000000000001/a1/source.png")).unwrap(),
        image
    );
    assert_eq!(fs::read(path("old.drifting")).unwrap(), before, "only read");

    let refused = |package: &Path| {
        let into = dir.path().join(format!("{}-out", package.display()));
        code(
            backup::extract_legacy(package, &into.join("db"), &into.join("assets"), &mut |_| {
                true
            })
            .unwrap_err(),
        )
    };
    // A file the manifest does not list.
    v1_package(
        &path("padded.drifting"),
        &[files[0], files[1], ("notes.txt", b"extra")],
        &v1_manifest(&files),
    );
    assert_eq!(refused(&path("padded.drifting")), backup::INVALID);
    // An asset changed after the backup was written.
    rewrite(
        &path("old.drifting"),
        &path("flipped.drifting"),
        |n, mut b| {
            if n.starts_with("assets/") {
                b[0] ^= 1;
            }
            Some(b)
        },
        None,
    );
    assert_eq!(refused(&path("flipped.drifting")), backup::INVALID);
    // An asset path 0.1 never wrote.
    let bad = [
        ("library.sqlite", database),
        ("assets/../escape/source.png", image),
    ];
    v1_package(&path("escape.drifting"), &bad, &v1_manifest(&bad));
    assert_eq!(refused(&path("escape.drifting")), backup::INVALID);
    // Not a 0.1 backup: this build's own format.
    let v2 = serde_json::json!({"format": "drifting-library-backup", "formatVersion": 2});
    v1_package(&path("v2.drifting"), &files, &v2.to_string());
    assert_eq!(refused(&path("v2.drifting")), backup::INVALID);
}

/// Writes over the page of the closed library's file that holds `marker`.
fn damage_page_with(root: &Path, marker: &str) {
    damage_at(root, |bytes, page| {
        let at = bytes
            .windows(marker.len())
            .position(|w| w == marker.as_bytes())
            .expect("the marker is stored as it is written");
        at / page * page
    });
}

/// Writes over one page of the closed library's file, the one that starts
/// where `find` says (in a file of `page` bytes a page).
fn damage_at(root: &Path, find: impl Fn(&[u8], usize) -> usize) {
    let db = root.join("library.sqlite");
    let page: usize = {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        conn.query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0))
            .unwrap() as usize
    };
    let mut bytes = fs::read(&db).unwrap();
    let start = find(&bytes, page);
    bytes[start..start + page].fill(0xFF);
    fs::write(&db, bytes).unwrap();
}

/// SAF-023: one bad page in one chapter kept the whole library out of every
/// backup.
#[test]
fn a_damaged_page_leaves_one_document_out_of_the_backup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = open(&root);
    // Long enough to need many pages of its own; not compressible.
    let long: String = (0..6000u64)
        .map(|n| format!("{:x}", n.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
        .collect();
    let middle = &long[long.len() / 2..long.len() / 2 + 24];
    create_in(&lib, "node:a", "book-1", "第一章");
    create_in(&lib, "node:b", "book-1", &long);
    create_in(&lib, "node:c", "book-2", "第三章");
    lib.local_set("ws", "recent", "[1]", None).unwrap();
    lib.close().unwrap();
    damage_page_with(&root, middle);

    let lib = open(&root);
    assert!(lib.load_copy("node:b").is_err());
    // The ones beside it are found all the same.
    for doc in ["node:a", "node:c"] {
        lib.open_doc(doc, OpenDoc::Existing).unwrap().close();
    }
    let package = dir.path().join("rest.drifting");
    let exported = lib.export_backup(&package, &HashMap::new()).unwrap();
    assert_eq!(exported.unreadable, ["node:b"]);
    assert_eq!(exported.documents, 2);
    lib.close().unwrap();

    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let staged = backup::stage(&other, &package, VERSION).unwrap();
    let (lib, _) = Library::restore_staged(&other, &staged, options()).unwrap();
    assert_eq!(body(&lib, "node:a"), "第一章\n");
    assert_eq!(body(&lib, "node:c"), "第三章\n");
    assert_eq!(
        lib.local_get("ws", "recent").unwrap().as_deref(),
        Some("[1]")
    );
    lib.close().unwrap();
}

/// SAF-023: the last page of a chapter names no next one, so SQLite read a
/// bad one without a word and the backup said nothing of it.
#[test]
fn a_damaged_last_page_is_told_too() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = open(&root);
    let long: String = (0..6000u64)
        .map(|n| format!("{:x}", n.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
        .collect();
    create_in(&lib, "node:a", "book-1", "第一章");
    create_in(&lib, "node:b", "book-1", &long);
    create_in(&lib, "node:c", "book-2", "第三章");
    lib.close().unwrap();
    // Its pages follow one another by the number each begins with: from the
    // one that holds the middle to the one with none after it.
    let middle = long[long.len() / 2..long.len() / 2 + 24].to_owned();
    damage_at(&root, |bytes, page| {
        let at = bytes
            .windows(middle.len())
            .position(|w| w == middle.as_bytes())
            .unwrap();
        let mut start = at / page * page;
        loop {
            let next = u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap());
            match next {
                0 => return start,
                n => start = (n as usize - 1) * page,
            }
        }
    });

    let lib = open(&root);
    assert!(lib.load_copy("node:b").is_err());
    let package = dir.path().join("rest.drifting");
    let exported = lib.export_backup(&package, &HashMap::new()).unwrap();
    assert_eq!(exported.unreadable, ["node:b"]);
    assert_eq!(exported.documents, 2);
    lib.close().unwrap();
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let staged = backup::stage(&other, &package, VERSION).unwrap();
    let (lib, _) = Library::restore_staged(&other, &staged, options()).unwrap();
    assert_eq!(body(&lib, "node:a"), "第一章\n");
    assert_eq!(body(&lib, "node:c"), "第三章\n");
    lib.close().unwrap();
}

/// The log of a database that is missing or does not open is kept beside
/// the other pre-restore copies and does not stand in the restore's way.
#[test]
fn a_backup_is_restored_where_only_the_log_of_the_library_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "第一章");
    let png = dir.path().join("a.png");
    fs::write(&png, b"\x89PNG one").unwrap();
    lib.import_asset(&source("book-1", "asset-1", &png))
        .unwrap();
    let package = dir.path().join("good.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    lib.close().unwrap();
    let wal = root.join("library.sqlite-wal");
    for left in ["missing", "damaged"] {
        fs::write(&wal, b"the last words").unwrap();
        if left == "missing" {
            fs::remove_file(root.join("library.sqlite")).unwrap();
        } else {
            fs::write(root.join("library.sqlite"), b"not a database").unwrap();
        }
        assert!(Library::open(&root, options()).is_err());
        let staged = backup::stage(&root, &package, VERSION).unwrap();
        // Stopped before the replacement, it is still where it was.
        let stopped = Library::restore_staged_with(&root, &staged, options(), &mut |p| {
            p.step != backup::Step::CopyAssets
        });
        assert!(stopped.is_err());
        assert_eq!(fs::read(&wal).unwrap(), b"the last words", "{left}");
        let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
        assert_eq!(body(&lib, "node:a"), "第一章\n");
        lib.close().unwrap();
        let kept = outcome.pre_restore.expect("what was there is kept");
        let log = if left == "missing" {
            kept
        } else {
            assert_eq!(fs::read(&kept).unwrap(), b"not a database");
            kept.with_extension("sqlite-wal")
        };
        assert_eq!(fs::read(log).unwrap(), b"the last words");
    }
}

/// X-saf-1: the copy saved before a restore called every book by its id.
#[test]
fn the_copy_before_a_restore_names_its_books() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let lib = open(&root);
    create_in(&lib, "node:a", "book-1", "第一章");
    let package = dir.path().join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    let mut staged = backup::stage(&root, &package, VERSION).unwrap();
    staged.name_current(HashMap::from([("book-1".into(), "甲书".into())]));
    lib.close().unwrap();
    let (lib, outcome) = Library::restore_staged(&root, &staged, options()).unwrap();
    let saved = backup::stage(&root, &outcome.pre_restore.unwrap(), VERSION).unwrap();
    assert_eq!(saved.summary().books[0].name.as_deref(), Some("甲书"));
    lib.close().unwrap();
}

/// IMP-061: a backup of a whole library is told from one book's file.
#[test]
fn a_whole_library_is_told_from_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir.path().join("library"));
    create_in(&lib, "node:a", "book-1", "第一章");
    let package = dir.path().join("b.drifting");
    lib.export_backup(&package, &HashMap::new()).unwrap();
    assert!(backup::is_backup(&package));
    let v1 = dir.path().join("v1.drifting");
    let files: [(&str, &[u8]); 1] = [("drifting.db", b"db")];
    v1_package(&v1, &files, &v1_manifest(&files));
    assert!(backup::is_backup(&v1), "0.1's too");
    let other = dir.path().join("other");
    v1_package(
        &other,
        &[],
        r#"{"format":"drifting.book","formatVersion":5}"#,
    );
    assert!(!backup::is_backup(&other));
    fs::write(&other, b"not a zip").unwrap();
    assert!(!backup::is_backup(&other));
    assert!(!backup::is_backup(&dir.path().join("missing")));
}
