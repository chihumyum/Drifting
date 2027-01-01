//! A library on a disk that can be unplugged (SAF-012). SQLite's map of the
//! write-ahead log's index killed the App the moment the disk was gone; the
//! library now only fails to save, and is whole when the disk is back.
//!
//! The disk is a small image `hdiutil` makes in a temporary folder.
#![cfg(target_os = "macos")]

mod common;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::*;
use dr_store::{DocHandle, Library, Origin, backup};

struct Disk {
    image: PathBuf,
    at: PathBuf,
    /// The disk macOS made of the image, as `/dev/disk4`, while it is there:
    /// the name goes to the next disk once this one is gone.
    device: Mutex<Option<String>>,
    _dir: tempfile::TempDir,
}

/// What it printed.
fn hdiutil(args: &[&str]) -> String {
    // Other tests attach theirs at the same time, and macOS may look into a
    // new disk for a moment.
    for left in (0..5).rev() {
        let done = Command::new("hdiutil").args(args).output().unwrap();
        if done.status.success() {
            return String::from_utf8_lossy(&done.stdout).into_owned();
        }
        let said = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(left > 0, "hdiutil {args:?}: {said}");
        std::thread::sleep(Duration::from_secs(1));
    }
    unreachable!()
}

/// Sets `flag` when it goes, by a panic too: the threads beside it wait for
/// the flag, and a panic they never hear of would leave them running.
struct AtTheEnd<'a>(&'a AtomicBool, bool);

impl Drop for AtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.store(self.1, Ordering::SeqCst);
    }
}

impl Disk {
    /// `format` in `hdiutil`'s words. SQLite finds the index the connections
    /// share by the file's inode number, which each format has its own of.
    fn new(format: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let disk = Self {
            image: dir.path().join("disk.dmg"),
            at: dir.path().join("mounted"),
            device: Mutex::default(),
            _dir: dir,
        };
        std::fs::create_dir(&disk.at).unwrap();
        let image = disk.image.to_str().unwrap();
        hdiutil(&[
            "create", "-quiet", "-size", "60m", "-fs", format, "-volname", "DRTEST", image,
        ]);
        disk.plug();
        disk
    }

    fn plug(&self) {
        let (image, at) = (self.image.to_str().unwrap(), self.at.to_str().unwrap());
        let said = hdiutil(&["attach", "-nobrowse", "-mountpoint", at, image]);
        // The whole disk comes first, its volumes after it.
        let device = said.split_whitespace().find(|w| w.starts_with("/dev/"));
        *self.device.lock().unwrap() = Some(device.expect(&said).to_owned());
    }

    /// Gone at once, whatever is open on it.
    fn pull(&self) {
        self.detach().unwrap();
    }

    /// On a busy machine `hdiutil` can take the volume away and then fail to
    /// let the disk go: trying again by the folder would find nothing there.
    fn detach(&self) -> Result<(), String> {
        let mut said = String::new();
        for _ in 0..5 {
            let Some(device) = self.device.lock().unwrap().clone() else {
                return Ok(());
            };
            let done = Command::new("hdiutil")
                .args(["detach", "-force", &device])
                .output()
                .unwrap();
            if done.status.success() || !self.attached() {
                *self.device.lock().unwrap() = None;
                return Ok(());
            }
            said = String::from_utf8_lossy(&done.stderr).into_owned();
            std::thread::sleep(Duration::from_secs(1));
        }
        Err(said)
    }

    fn attached(&self) -> bool {
        hdiutil(&["info"]).contains(self.image.to_str().unwrap())
    }

    fn library(&self) -> PathBuf {
        self.at.join("library")
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = self.detach();
    }
}

fn index_file(root: &Path) -> PathBuf {
    root.join("library.sqlite-shm")
}

fn whole(root: &Path) {
    let conn = rusqlite::Connection::open(root.join("library.sqlite")).unwrap();
    let found: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(found, "ok");
}

/// On the computer's own disk SQLite works as it always did.
#[test]
fn the_index_of_a_library_on_the_own_disk_is_a_file_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(dir.path());
    create(&lib, "node:a").close();
    assert!(index_file(dir.path()).is_file());
    // Another process can read it beside the App.
    let beside = Library::open_read_only(dir.path(), options()).unwrap();
    assert!(beside.doc_info("node:a").unwrap().is_some());
    lib.close().unwrap();
}

/// How many characters `node:a` has, as stored.
fn stored(lib: &Library) -> usize {
    match lib.doc_info("node:a").unwrap() {
        Some(_) => text(&lib.load_copy("node:a").unwrap())
            .trim_end()
            .chars()
            .count(),
        None => 0,
    }
}

fn type_one(h: &DocHandle) -> dr_store::Result<()> {
    h.write(Origin::User, |doc| {
        doc.get_text(synthetic::BODY).insert(0, "字").unwrap();
    })
    .map(|_| ())
}

/// How often the disk is pulled: each time takes seconds on a busy machine.
/// Six passed when this was written (2026-12-29).
const PULLS: u64 = 2;

/// Pulled in the middle of writing and reading: from then on every write is
/// an error, and nothing that was said to be saved is missing when it is
/// back.
#[test]
fn a_pulled_disk_is_an_error_and_the_library_is_whole_when_it_is_back() {
    for format in ["APFS", "ExFAT"] {
        pulled_while_writing(format);
    }
}

fn pulled_while_writing(format: &str) {
    let disk = Disk::new(format);
    let root = disk.library();
    let mut saved = 0;
    for round in 0..PULLS {
        let lib = open(&root);
        assert!(!index_file(&root).exists(), "the index is in memory");
        let h = create(&lib, "node:a");
        let pulled = AtomicBool::new(false);
        std::thread::scope(|s| {
            // Reads beside the writes, on the other connection.
            s.spawn(|| {
                let mut after = 0;
                while after < 20 {
                    after += usize::from(pulled.load(Ordering::SeqCst));
                    let _ = lib.load_copy("node:a");
                    let _ = lib.docs(None, None);
                }
            });
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300 + round * 70));
                let _pulled = AtTheEnd(&pulled, true);
                disk.pull();
            });
            let mut failed = 0;
            while failed < 20 {
                let gone = pulled.load(Ordering::SeqCst);
                if type_one(&h).is_ok() {
                    assert!(!gone, "nothing is saved where no disk is");
                    assert_eq!(failed, 0, "nothing is saved after an error");
                    saved += 1;
                } else {
                    failed += 1;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        });
        // Every other time the disk is back before the library is closed: it
        // stays as it was left, for the App to be opened again.
        let back_first = round % 2 == 1;
        if back_first {
            disk.plug();
            assert!(type_one(&h).is_err(), "nothing is saved after an error");
        }
        h.close();
        // The rest cannot be saved either, and closing says so or not; it
        // only has to end.
        let _ = lib.close();
        if !back_first {
            assert!(!root.exists(), "nothing was written where the disk was");
            disk.plug();
        }
        whole(&root);
        let lib = open(&root);
        let there = stored(&lib);
        assert!(there >= saved, "{format} {round}: {there} of {saved} there");
        saved = there;
        lib.close().unwrap();
    }
}

/// Writes, reads and whole-library backups at once, each on a connection of
/// its own: they share the index in memory.
#[test]
fn connections_share_the_index_in_memory() {
    for format in ["APFS", "HFS+J", "ExFAT", "MS-DOS"] {
        share_the_index(format);
    }
}

fn share_the_index(format: &str) {
    const WRITES: usize = 150;
    let disk = Disk::new(format);
    let root = disk.library();
    let out = tempfile::tempdir().unwrap();
    let lib = open(&root);
    let h = create(&lib, "node:a");
    let writing = AtomicBool::new(true);
    std::thread::scope(|s| {
        s.spawn(|| {
            let _written = AtTheEnd(&writing, false);
            for _ in 0..WRITES {
                type_one(&h).unwrap();
            }
        });
        s.spawn(|| {
            let mut last = 0;
            while writing.load(Ordering::SeqCst) {
                let now = stored(&lib);
                assert!(now >= last, "{now} after {last}");
                last = now;
            }
        });
        let mut made = 0;
        while made == 0 || writing.load(Ordering::SeqCst) {
            let package = out.path().join(format!("{made}.drifting"));
            let summary = lib.export_backup(&package, &HashMap::new()).unwrap();
            assert_eq!((summary.documents, summary.unreadable.len()), (1, 0));
            made += 1;
        }
    });
    assert_eq!(stored(&lib), WRITES, "{format}");
    assert!(!index_file(&root).exists(), "{format}");
    h.close();
    // A restore closes it, puts another in its place and opens that.
    let package = out.path().join("0.drifting");
    let staged = backup::stage(&root, &package, VERSION).unwrap();
    lib.close().unwrap();
    whole(&root);
    let (lib, _) = Library::restore_staged(&root, &staged, options()).unwrap();
    assert!(stored(&lib) <= WRITES);
    assert!(!index_file(&root).exists());
    lib.close().unwrap();
}

const LIBRARY: &str = "DR_TEST_REMOVABLE_LIBRARY";

/// The process [`a_killed_app_leaves_a_whole_library`] kills: says after
/// each character that it is saved.
#[test]
#[ignore = "run by a_killed_app_leaves_a_whole_library"]
fn writes_until_it_is_killed() {
    let Some(root) = std::env::var_os(LIBRARY) else {
        return;
    };
    let lib = open(Path::new(&root));
    let h = create(&lib, "node:a");
    for _ in 0..100_000 {
        type_one(&h).unwrap();
        println!("\nsaved");
    }
}

/// The index goes with the process; the next one makes it from the log.
#[test]
fn a_killed_app_leaves_a_whole_library() {
    let disk = Disk::new("HFS+J");
    let root = disk.library();
    let mut saved = 0;
    for round in 0..5 {
        let mut app = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "writes_until_it_is_killed", "--ignored"])
            .arg("--nocapture")
            .env(LIBRARY, &root)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let said = BufReader::new(app.stdout.take().unwrap());
        let mut lines = said.lines().map_while(Result::ok).filter(|l| l == "saved");
        for _ in 0..(40 + round * 37) {
            lines.next().expect("it writes");
            saved += 1;
        }
        // While it has the library, no other one gets in.
        assert!(Library::open(&root, options()).is_err());
        app.kill().unwrap();
        app.wait().unwrap();
        saved += lines.count();
        let lib = open(&root);
        let there = stored(&lib);
        assert!(there >= saved, "round {round}: {there} of {saved} there");
        saved = there;
        lib.close().unwrap();
        whole(&root);
    }
}
