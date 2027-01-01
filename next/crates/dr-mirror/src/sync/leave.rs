//! A project deleted for good: the files the App wrote for it go with it,
//! as 0.1 has it. What the author put in the folder stays, and so does a
//! file changed since the App last read it.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use dr_model::id::BookId;
use dr_store::Library;

use crate::{
    Options, disk,
    ledger::{Ledger, ProjectRow, SCOPE},
};

use super::{Pass, Result, unsafe_io};

/// What a system writes into a folder somebody looked at.
const SYSTEM_FILES: [&str; 2] = [".DS_Store", "Thumbs.db"];

impl Pass<'_> {
    /// Clears away after the projects deleted for good (of `books`, or any)
    /// and says which those are. A folder that is away now, or a file that
    /// would not go, has its turn in a later pass over every project; nobody
    /// is told, the project is gone.
    pub(super) fn leave_deleted(
        &self,
        books: Option<&BTreeSet<BookId>>,
    ) -> Result<BTreeSet<BookId>> {
        let lib = self.ws.library();
        let mut gone = BTreeSet::new();
        match books {
            Some(books) => {
                for book in books {
                    if lib.book_purged(book.as_str())? {
                        gone.insert(book.clone());
                    }
                }
            }
            None => gone.extend(
                lib.purged_books()?
                    .iter()
                    .filter_map(|purged| BookId::parse(&purged.book_id).ok()),
            ),
        }
        for book in &gone {
            if self.stopped() || lib.local_entries(SCOPE, Some(book.as_str()))?.is_empty() {
                continue;
            }
            let Some(root) = Self::reachable(self.root_of(book)) else {
                continue;
            };
            if let Err(err) = leave(lib, self.options, &root, book) {
                log::warn!("Markdown folder of a deleted project: {err}");
            }
        }
        Ok(gone)
    }
}

fn leave(lib: &Library, options: &Options, root: &Path, book: &BookId) -> Result<()> {
    let ledger = Ledger::new(lib, book, root);
    if let Some(row) = ledger.project()? {
        for folder in std::iter::once(&row.folder).chain(&row.renaming) {
            let Ok(dir) = disk::checked(root, folder, false) else {
                continue;
            };
            if disk::claimed_by(&dir, &options.installation, &options.app, book.as_str())? {
                take_out(&dir, &row, &ledger)?;
            }
        }
    }
    // The folders it had elsewhere before stay as they are.
    ledger.forget()?;
    Ok(())
}

/// The App's own files out of `dir`, each only as the App last knew it, then
/// the folders that leaves empty.
fn take_out(dir: &Path, row: &ProjectRow, ledger: &Ledger<'_>) -> Result<()> {
    let files = ledger.files()?;
    let written = files
        .values()
        .flat_map(|file| std::iter::once(&file.current).chain(&file.outgoing))
        .filter_map(|version| Some((version.path.as_str(), version.sha()?)))
        .chain(
            row.copies
                .values()
                .map(|copy| (copy.path.as_str(), copy.sha.as_str())),
        );
    let mut folders = row.directories.clone();
    let mut refused = None;
    for (rel, sha) in written {
        folders.extend(
            Path::new(rel)
                .ancestors()
                .skip(1)
                .filter_map(Path::to_str)
                .filter(|folder| !folder.is_empty())
                .map(str::to_owned),
        );
        if let Err(err) = take(dir, rel, sha) {
            refused = Some(err);
        }
    }
    // The ones inside come after those they are in.
    for folder in folders.iter().rev() {
        if let Ok(path) = disk::checked(dir, folder, false) {
            remove_bare(&path);
        }
    }
    if let Some(err) = refused {
        return Err(err.into());
    }
    disk::give_up_claim(dir)?;
    remove_bare(&dir.join(disk::META_DIR));
    remove_bare(dir);
    Ok(())
}

fn take(dir: &Path, rel: &str, sha: &str) -> io::Result<()> {
    let removed = disk::checked(dir, rel, false).and_then(|path| {
        match disk::remove_checked(&path, sha)? {
            // Saved outside in that moment: it goes back.
            Some(held) => disk::restore_moved(&held, &path),
            None => Ok(()),
        }
    });
    match removed {
        // Changed since, gone already, or something else took its place.
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::NotFound
            ) || unsafe_io(&err) =>
        {
            Ok(())
        }
        other => other,
    }
}

/// Removes `dir` when nothing is left in it but what the system put there.
fn remove_bare(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir).and_then(|all| all.collect::<io::Result<Vec<_>>>()) else {
        return;
    };
    if entries
        .iter()
        .all(|entry| SYSTEM_FILES.iter().any(|name| entry.file_name() == *name))
    {
        for entry in entries {
            let _ = fs::remove_file(entry.path());
        }
        let _ = fs::remove_dir(dir);
    }
}
