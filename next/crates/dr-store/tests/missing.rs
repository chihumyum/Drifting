//! A library that is not there any more, or not all of it: opening says so,
//! makes no new one in its place and leaves what is in the folder alone.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use dr_store::{Library, Origin, StoreError};

fn refused(root: &Path) -> StoreError {
    Library::open(root, options())
        .err()
        .expect("no library is made there")
}

fn files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), sha256_file(&p)))
        .collect();
    out.sort();
    out
}

/// A library with a document and a log beside it, as a process that was
/// killed leaves them.
fn killed(root: &Path) {
    let at = root.with_extension("running");
    // More than the log will hold: the end of it is in the file alone.
    let lib = open(&at);
    for n in 0..8 {
        let h = create(&lib, &format!("node:old-{n}"));
        insert(&h, Origin::User, 0, &"早先写的。".repeat(2000));
    }
    lib.close().unwrap();
    let lib = open(&at);
    let h = create(&lib, "node:a");
    insert(&h, Origin::User, 0, "写了几个月的书");
    lib.sync_to_disk().unwrap();
    insert(&h, Origin::User, 0, "最后一句。");
    h.flush().unwrap();
    fs::create_dir_all(root).unwrap();
    for file in ["library.sqlite", "library.sqlite-wal"] {
        fs::copy(at.join(file), root.join(file)).unwrap();
    }
    drop(h);
    lib.close().unwrap();
    // Windows does not read a file another handle has locked.
    fs::copy(at.join("library.lock"), root.join("library.lock")).unwrap();
}

#[test]
fn a_missing_database_is_not_replaced_by_an_empty_one() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("library");
    open(&root).close().unwrap();
    fs::remove_file(root.join("library.sqlite")).unwrap();
    let _ = fs::remove_file(root.join("library.sqlite-wal"));
    let before = files(&root);
    assert_eq!(refused(&root).code(), "library-missing");
    assert_eq!(files(&root), before, "nothing was made there");

    // An empty file (a synced folder that has not come down) is the same.
    fs::write(root.join("library.sqlite"), b"").unwrap();
    assert_eq!(refused(&root).code(), "library-missing");
    assert_eq!(fs::read(root.join("library.sqlite")).unwrap(), b"");
}

#[test]
fn the_log_of_a_missing_database_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("library");
    killed(&root);
    fs::remove_file(root.join("library.sqlite")).unwrap();
    // A library this build has not opened yet left no mark.
    fs::write(root.join("library.lock"), b"").unwrap();
    let wal = root.join("library.sqlite-wal");
    let (size, sha) = (fs::metadata(&wal).unwrap().len(), sha256_file(&wal));
    assert!(size > 0);
    assert_eq!(refused(&root).code(), "library-missing");
    assert_eq!(
        (fs::metadata(&wal).unwrap().len(), sha256_file(&wal)),
        (size, sha)
    );
}

#[test]
fn a_folder_that_held_no_library_gets_one() {
    let tmp = tempfile::tempdir().unwrap();
    // No folder at all, as after the author renamed it.
    let root = tmp.path().join("library");
    open(&root).close().unwrap();
    fs::rename(&root, tmp.path().join("kept")).unwrap();
    open(&root).close().unwrap();
    // The first start was cut off before its library was made.
    let first = tmp.path().join("first");
    fs::create_dir_all(&first).unwrap();
    fs::write(first.join("library.lock"), b"").unwrap();
    open(&first).close().unwrap();
}

#[test]
fn a_database_cut_short_beside_its_log_is_damaged() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("library");
    killed(&root);
    // Whole, it opens with its last sentence.
    let whole = tmp.path().join("whole");
    fs::create_dir_all(&whole).unwrap();
    for (file, _) in files(&root) {
        fs::copy(&file, whole.join(file.file_name().unwrap())).unwrap();
    }
    let lib = open(&whole);
    assert_eq!(
        text(&lib.load_copy("node:a").unwrap()),
        "最后一句。写了几个月的书\n"
    );
    lib.close().unwrap();

    let db = root.join("library.sqlite");
    let len = fs::metadata(&db).unwrap().len();
    fs::OpenOptions::new()
        .write(true)
        .open(&db)
        .unwrap()
        .set_len(len / 4 * 3)
        .unwrap();
    let before = sha256_file(&db);
    let code = refused(&root).code();
    assert!(
        ["invalid:integrity-check", "sqlite:database-corrupt"].contains(&code.as_str()),
        "{code}"
    );
    assert_eq!(sha256_file(&db), before);
}

#[test]
fn a_library_moved_aside_leaves_room_for_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("library");
    killed(&root);
    fs::remove_file(root.join("library.sqlite")).unwrap();
    let aside = Library::move_aside(&root).unwrap();
    assert!(aside.join("library.sqlite-wal").is_file());
    assert!(!root.exists());
    open(&root).close().unwrap();
}
