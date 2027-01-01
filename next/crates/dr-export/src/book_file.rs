//! One book in one file: `.driftingproject`, format version 5 (`kernel-v5.md` §18).
//! Earlier book-file formats (2, 3 and 4) are refused as older formats, and
//! version 1 (written by the 0.1 client) is refused as legacy; `docs/book-transfer.md`.
//!
//! ```text
//! manifest.json                          format, version, title, checksums
//! docs/<n>.loro                          each document's Loro snapshot
//! assets/<asset>/<variant>.<ext>         every stored variant, as stored
//! ```
//!
//! The 0.1 rules, on Loro:
//!
//! - **The whole book travels**: the book document (chapters, ideas,
//!   storylines, elements, categories, relations, comments, materials,
//!   Plot Grids, acts, time pins, facts, Project Memory, writing days, and
//!   what is in the book's trash) and every prose document of it, with
//!   their history; images and PDFs with every stored variant. Device-local
//!   state (recently opened, layout), history labels and the derived index
//!   stay behind; the index is rebuilt.
//! - **An import always adds a new book** and never touches another one,
//!   even the book it came from: every id is new. (Not so a book that moves
//!   between two libraries of this device under its own id, [`copy_book`].)
//!   Inside each document's
//!   changes (Loro's JSON form), the book's ids, those that name a document,
//!   and the ids derived from them (`rt-generic:<book>`, a generated TODO's
//!   `todo:…:<document>#<block>`, location links) are rewritten, and the
//!   deterministic first change of each document is moved onto the new
//!   document's genesis peer, so it is exactly what this build writes for
//!   the new id. The text of the prose is never touched. Comment anchors and
//!   block ids keep working: the changes keep their ids.
//! - **Nothing half-imported is left**: prose documents are written first
//!   and the book document last (the book appears with it); on any failure
//!   whatever was written is removed again.
//! - Version 1 files (a CBOR map holding a 0.1 sync package with Yjs state)
//!   cannot be read here: import them into Drifting 0.1, then hand the
//!   library over (P0-E). A file is at most 1 GiB, as in 0.1.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dr_doc::peer::genesis_peer;
use dr_doc::schema::{self, GENESIS_VERSION};
use dr_model::id::{BookId, DocId, DocKind, new_uuid_v7};
use dr_store::asset::{AssetRecord, MAX_COPY_BYTES, Variant};
use dr_store::{DocHead, Library};
use dr_workspace::Workspace;
use dr_workspace::sync::SYNC_STATE_SCOPE;
use loro::json::{JsonChange, JsonOpContent, ListOp, MapOp, MovableListOp, TextOp, TreeOp};
use loro::{ContainerID, ExportMode, LoroDoc, LoroValue, VersionVector};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::files::readable_stem;

mod v3;

pub const FORMAT: &str = "drifting.book";
/// 5 from `kernel-v5.md` §18: unified entries, asset-library folders
/// (`asset_folders`), media modules, file links and `layout:<book>` travel in
/// the archive. Only this version is read; formats 2, 3 and 4 are refused as
/// older book-file formats.
pub const FORMAT_VERSION: u32 = 5;
pub const EXTENSION: &str = "driftingproject";
/// What the 0.1 client and development builds before 2026-11-14 named
/// these files. Import reads a file by its content, so one still named this
/// way is read (or, written by 0.1, refused with the reason).
pub const LEGACY_EXTENSION: &str = "driftingbook";
/// The largest book file read or written (the 0.1 limit).
pub const MAX_BYTES: u64 = 1024 * 1024 * 1024;

const MANIFEST: &str = "manifest.json";

/// Why a book file could not be written or read, by the 0.1 dialog's
/// reasons (`projectPicker.bookTransfer.*`).
#[derive(Debug, thiserror::Error)]
pub enum BookFileError {
    /// Not a Drifting book at all.
    #[error("the file is not a Drifting book")]
    NotABook,
    /// A 0.1 book (version 1): import it into Drifting 0.1 first.
    #[error("the book was exported by Drifting 0.1; open it there and hand the library over")]
    Legacy,
    /// Made by a newer Drifting.
    #[error("the book was exported by a newer Drifting")]
    Newer,
    /// Exported in an earlier book-file format this build no longer reads
    /// (formats 2, 3 and 4).
    #[error("the book is in an earlier book-file format no longer read")]
    Older,
    #[error("the book is larger than a book file can hold")]
    TooLarge,
    /// It never stood still long enough to be read as it was at one moment.
    #[error("the book kept changing while it was exported")]
    Changing,
    /// Damaged: a checksum, a document or the manifest does not hold up.
    #[error("the book file is damaged: {0}")]
    Damaged(String),
    #[error(transparent)]
    Workspace(#[from] dr_workspace::WsError),
    #[error(transparent)]
    Store(#[from] dr_store::StoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{import}; incomplete import cleanup failed: {cleanup}")]
    Rollback {
        import: Box<BookFileError>,
        cleanup: dr_store::StoreError,
    },
}

pub type Result<T, E = BookFileError> = std::result::Result<T, E>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DocEntry {
    id: String,
    path: String,
    sha256: String,
    size_bytes: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AssetEntry {
    asset: String,
    variant: String,
    mime: String,
    ext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<u32>,
    path: String,
    sha256: String,
    size_bytes: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format: String,
    format_version: u32,
    app_version: String,
    exported_at_ms: i64,
    title: String,
    book: String,
    documents: Vec<DocEntry>,
    assets: Vec<AssetEntry>,
}

/// Enough of a manifest to tell the version apart.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    format: String,
    format_version: u32,
}

/// What a book file holds (written or read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookFileSummary {
    /// The book's id in the library it was written from or read into.
    pub book: String,
    pub title: String,
    pub documents: usize,
    /// How many of the documents are conversations with the Agent.
    pub conversations: usize,
    /// Asset variant files.
    pub assets: usize,
    /// The file's size (0 without a file: [`copy_book`]).
    pub bytes: u64,
    /// The names of the images and PDFs whose file is gone from this device,
    /// so an export went without them; the book still names them.
    pub missing: Vec<String>,
    /// The documents an export went without, damaged where they are stored
    /// (their ids).
    pub unreadable: Vec<String>,
}

/// How far an export or import is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// `<title>.driftingproject`, named as the book's Markdown folder is.
pub fn book_filename(title: &str) -> String {
    format!("{}.{EXTENSION}", readable_stem(title))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The book's title for the native save panel, on either supported schema.
pub fn book_title(ws: &Workspace, book: &str) -> Result<String> {
    v3::title(ws.library(), book)
}

/// The documents of a book, its book document last: an import writes it last too.
fn documents_of(lib: &Library, book: &str) -> Result<Vec<String>> {
    let book_doc = DocId::Book(book.parse().map_err(|_| BookFileError::NotABook)?).to_string();
    let mut docs: Vec<String> = lib
        .docs(Some(book), None)?
        .into_iter()
        .map(|d| d.doc_id)
        .filter(|d| d != &book_doc)
        .collect();
    docs.sort();
    docs.push(book_doc);
    Ok(docs)
}

/// The snapshot of `doc`. None for one registered but never written: it has nothing to
/// carry, and is created again when first opened.
fn snapshot_of(lib: &Library, doc: &str) -> Result<Option<Vec<u8>>> {
    match lib.load_copy(doc) {
        Ok(copy) => copy
            .export(ExportMode::Snapshot)
            .map(Some)
            .map_err(|e| BookFileError::Damaged(format!("{doc}: {e}"))),
        Err(dr_store::StoreError::NotFound(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// How long an export waits for a book that is being written to stand still.
const SETTLE: Duration = Duration::from_secs(30);

/// A book as it is at one moment.
struct Captured {
    title: String,
    /// Each document's id and snapshot, the book document last.
    docs: Vec<(String, Vec<u8>)>,
    assets: Vec<AssetRecord>,
    /// The documents that cannot be read: never the book document, without
    /// which there is no book.
    unreadable: Vec<String>,
}

/// Reads book `book` of `lib` at one moment, though an Agent, sync or the
/// author may be writing it: what changed while it was read is read again
/// until nothing did. `read` hears how many of its documents are in.
fn capture(lib: &Library, book: &str, read: &dyn Fn(usize)) -> Result<Captured> {
    let until = Instant::now() + SETTLE;
    let mut docs: BTreeMap<String, (Option<DocHead>, Option<Vec<u8>>)> = BTreeMap::new();
    let mut unreadable: BTreeSet<String> = BTreeSet::new();
    let book_doc = DocId::Book(book.parse().map_err(|_| BookFileError::NotABook)?).to_string();
    loop {
        let state = v3::State::read(lib, book)?;
        docs.retain(|id, _| state.docs.contains_key(id));
        unreadable.retain(|id| state.docs.contains_key(id));
        let stale: Vec<_> = state
            .docs
            .iter()
            .filter(|(id, head)| docs.get(*id).is_none_or(|(had, _)| had != *head))
            .collect();
        for (id, head) in stale {
            unreadable.remove(id);
            let bytes = match snapshot_of(lib, id) {
                Err(BookFileError::Store(e)) if e.is_unreadable() && *id != book_doc => {
                    unreadable.insert(id.clone());
                    None
                }
                read => read?,
            };
            docs.insert(id.clone(), (head.clone(), bytes));
            read(docs.len());
        }
        let assets = lib.assets_of_book(book)?;
        if v3::State::read(lib, book)? == state {
            let docs: Vec<_> = documents_of(lib, book)?
                .into_iter()
                .filter_map(|id| {
                    let bytes = docs.remove(&id)?.1?;
                    Some((id, bytes))
                })
                .collect();
            let (_, book_doc) = docs.last().ok_or(BookFileError::NotABook)?;
            return Ok(Captured {
                title: v3::title_in(book, book_doc)?,
                docs,
                assets,
                unreadable: unreadable.into_iter().collect(),
            });
        }
        if Instant::now() > until {
            return Err(BookFileError::Changing);
        }
    }
}

/// Writes book `book` of `ws` to `dest` (whole or not at all), as it is at one
/// moment. An image or PDF whose file is gone from this device stays behind
/// ([`BookFileSummary::missing`]), and so does a document whose stored bytes
/// are damaged ([`BookFileSummary::unreadable`]). `progress` hears each
/// document and asset file.
pub fn export_book(
    ws: &Workspace,
    book: &str,
    dest: &Path,
    progress: &dyn Fn(Progress),
) -> Result<BookFileSummary> {
    let lib = ws.library();
    let total = lib.docs(Some(book), None)?.len() + lib.assets_of_book(book)?.len();
    let Captured {
        title,
        docs,
        assets,
        unreadable,
    } = capture(lib, book, &|done| {
        progress(Progress {
            done: done.min(total),
            total,
        })
    })?;

    let dir = match dest.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| book_filename(&title));
    let temp = dir.join(format!(".{name}.{}.part", std::process::id()));
    let mut missing = BTreeSet::new();
    let written = (|| -> Result<Manifest> {
        let mut zip = ZipWriter::new(File::create(&temp)?);
        let deflated = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(true);
        let stored = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true);
        let mut size = 0u64;
        let mut documents = Vec::new();
        for (id, bytes) in &docs {
            let path = format!("docs/{}.loro", documents.len());
            zip.start_file(&path, deflated)
                .map_err(|e| BookFileError::Damaged(e.to_string()))?;
            zip.write_all(bytes)?;
            size += bytes.len() as u64;
            documents.push(DocEntry {
                id: id.clone(),
                path,
                sha256: sha256_hex(bytes),
                size_bytes: bytes.len() as u64,
            });
        }
        let with_source = with_source(&assets);
        let mut files = Vec::new();
        for (i, a) in assets.iter().enumerate() {
            let bytes = match std::fs::read(&a.path) {
                _ if !with_source.contains(&a.asset_id) => None,
                Ok(bytes) if bytes.len() as u64 == a.size => Some(bytes),
                Ok(_) => None,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            let Some(bytes) = bytes else {
                // A smaller copy that is gone is made again from its source.
                if a.variant == Variant::Source {
                    missing.insert(a.asset_id.clone());
                }
                continue;
            };
            let path = format!("assets/{}/{}.{}", a.asset_id, a.variant.as_str(), a.ext);
            zip.start_file(&path, stored)
                .map_err(|e| BookFileError::Damaged(e.to_string()))?;
            zip.write_all(&bytes)?;
            size += bytes.len() as u64;
            if size > MAX_BYTES {
                return Err(BookFileError::TooLarge);
            }
            files.push(AssetEntry {
                asset: a.asset_id.clone(),
                variant: a.variant.as_str().to_owned(),
                mime: a.mime.clone(),
                ext: a.ext.clone(),
                width: a.width,
                height: a.height,
                path,
                sha256: sha256_hex(&bytes),
                size_bytes: bytes.len() as u64,
            });
            progress(Progress {
                done: (docs.len() + i + 1).min(total),
                total,
            });
        }
        let manifest = Manifest {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION,
            app_version: lib.options().app_version.clone(),
            exported_at_ms: now_ms(),
            title: title.clone(),
            book: book.to_owned(),
            documents,
            assets: files,
        };
        zip.start_file(MANIFEST, deflated)
            .map_err(|e| BookFileError::Damaged(e.to_string()))?;
        zip.write_all(&serde_json::to_vec_pretty(&manifest).expect("a manifest serializes"))?;
        let file = zip
            .finish()
            .map_err(|e| BookFileError::Damaged(e.to_string()))?;
        file.sync_all()?;
        Ok(manifest)
    })();
    let manifest = match written {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
    };
    if let Err(e) = std::fs::rename(&temp, dest) {
        let _ = std::fs::remove_file(&temp);
        return Err(e.into());
    }
    let bytes = std::fs::metadata(dest)?.len();
    let (_, book_doc) = docs.last().ok_or(BookFileError::NotABook)?;
    Ok(BookFileSummary {
        book: book.to_owned(),
        title,
        documents: manifest.documents.len(),
        conversations: conversations(docs.iter().map(|(id, _)| id.as_str())),
        assets: manifest.assets.len(),
        bytes,
        missing: v3::asset_names(book, book_doc, &missing)?,
        unreadable,
    })
}

fn conversations<'a>(docs: impl Iterator<Item = &'a str>) -> usize {
    docs.filter(|id| matches!(DocId::parse(id), Ok(DocId::Conversation(_))))
        .count()
}

/// The assets of `stored` whose source file is on this device.
fn with_source(stored: &[AssetRecord]) -> BTreeSet<String> {
    stored
        .iter()
        .filter(|a| a.variant == Variant::Source && a.has_file())
        .map(|a| a.asset_id.clone())
        .collect()
}

/// A book on its way into a library: a checked book file, or a book of another library.
struct Contents {
    /// Its id where it comes from.
    book: String,
    title: String,
    /// Each document's id and snapshot, the book document last.
    docs: Vec<(String, Vec<u8>)>,
    assets: Vec<AssetFile>,
}

/// One stored variant of an asset.
struct AssetFile {
    asset: String,
    variant: Variant,
    mime: String,
    ext: String,
    width: Option<u32>,
    height: Option<u32>,
    bytes: AssetBytes,
}

enum AssetBytes {
    Read(Vec<u8>),
    /// Still in the library it comes from.
    At(PathBuf),
}

/// An asset variant by its stored name.
fn variant(name: &str) -> Option<Variant> {
    [Variant::Source, Variant::Display, Variant::Thumbnail]
        .into_iter()
        .find(|v| v.as_str() == name)
}

/// Whether `head` looks like a 0.1 book file (a CBOR map naming the
/// format).
fn is_legacy(head: &[u8]) -> bool {
    let map = head.first().is_some_and(|b| (0xa0..=0xbf).contains(b));
    map && head.windows(FORMAT.len()).any(|w| w == FORMAT.as_bytes())
}

fn read_file(path: &Path) -> Result<Contents> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_BYTES {
        return Err(BookFileError::TooLarge);
    }
    let mut head = vec![0u8; 512];
    let n = File::open(path)?.read(&mut head)?;
    head.truncate(n);
    let mut zip = match ZipArchive::new(File::open(path)?) {
        Ok(z) => z,
        Err(_) if is_legacy(&head) => return Err(BookFileError::Legacy),
        Err(_) => return Err(BookFileError::NotABook),
    };
    let mut entry = |name: &str, limit: u64| -> Result<Vec<u8>> {
        let mut f = zip
            .by_name(name)
            .map_err(|_| BookFileError::Damaged(format!("{name} is missing")))?;
        if f.size() > limit {
            return Err(BookFileError::TooLarge);
        }
        let mut out = Vec::with_capacity(f.size() as usize);
        // A failed read here is a damaged entry (its CRC or its deflate
        // stream), not the disk.
        f.read_to_end(&mut out)
            .map_err(|e| BookFileError::Damaged(format!("{name}: {e}")))?;
        Ok(out)
    };
    let raw = entry(MANIFEST, 64 * 1024 * 1024).map_err(|e| match e {
        BookFileError::Damaged(_) => BookFileError::NotABook,
        e => e,
    })?;
    let header: Header = serde_json::from_slice(&raw).map_err(|_| BookFileError::NotABook)?;
    if header.format != FORMAT {
        return Err(BookFileError::NotABook);
    }
    if header.format_version > FORMAT_VERSION {
        return Err(BookFileError::Newer);
    }
    // 2..=4: earlier book-file formats before `kernel-v5.md` §18, no longer read.
    if (2..FORMAT_VERSION).contains(&header.format_version) {
        return Err(BookFileError::Older);
    }
    if header.format_version < FORMAT_VERSION {
        return Err(BookFileError::Legacy);
    }
    let manifest: Manifest = serde_json::from_slice(&raw)
        .map_err(|e| BookFileError::Damaged(format!("manifest: {e}")))?;
    let mut checked = |path: &str, sha: &str, size: u64| -> Result<Vec<u8>> {
        let bytes = entry(path, MAX_BYTES)?;
        if bytes.len() as u64 != size || sha256_hex(&bytes) != sha {
            return Err(BookFileError::Damaged(format!(
                "{path} does not match its checksum"
            )));
        }
        Ok(bytes)
    };
    let mut docs = Vec::new();
    for d in &manifest.documents {
        DocId::parse(&d.id).map_err(|e| BookFileError::Damaged(format!("{}: {e}", d.id)))?;
        docs.push((d.id.clone(), checked(&d.path, &d.sha256, d.size_bytes)?));
    }
    let mut assets = Vec::new();
    for a in &manifest.assets {
        let Some(variant) = variant(&a.variant) else {
            return Err(BookFileError::Damaged(format!(
                "{}: unknown variant",
                a.path
            )));
        };
        assets.push(AssetFile {
            asset: a.asset.clone(),
            variant,
            mime: a.mime.clone(),
            ext: a.ext.clone(),
            width: a.width,
            height: a.height,
            bytes: AssetBytes::Read(checked(&a.path, &a.sha256, a.size_bytes)?),
        });
    }
    let book_doc = DocId::Book(
        manifest
            .book
            .parse()
            .map_err(|_| BookFileError::Damaged("the book id".into()))?,
    )
    .to_string();
    if docs.last().is_none_or(|(d, _)| *d != book_doc) {
        return Err(BookFileError::Damaged(
            "the book document is missing".into(),
        ));
    }
    Ok(Contents {
        book: manifest.book,
        title: manifest.title,
        docs,
        assets,
    })
}

/// Old ids to new ones, and old genesis peers to new ones.
#[derive(Default)]
struct Rewrite {
    /// Every id stays what it is.
    keep: bool,
    ids: HashMap<String, String>,
    peers: HashMap<u64, u64>,
    checkpoints: HashMap<String, String>,
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// A uuid (any version, lower or upper hex) at the start of `s`.
fn uuid_at(s: &[u8]) -> bool {
    s.len() >= 36
        && s[..36].iter().enumerate().all(|(i, &b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => is_hex(b),
        })
}

impl Rewrite {
    /// The book as it is, under its own ids.
    fn keep(read: &Contents) -> Self {
        let ids = read.assets.iter().map(|a| &a.asset).chain([&read.book]);
        Self {
            keep: true,
            ids: ids.map(|id| (id.clone(), id.clone())).collect(),
            ..Self::default()
        }
    }

    /// A document's new id: its owner's id swapped (`node:<id>`,
    /// `template:category:<id>`…), whatever form the owner's id takes.
    fn doc_id(&self, id: &str) -> Option<String> {
        if self.keep {
            return Some(id.to_owned());
        }
        match DocId::parse(id).ok()? {
            DocId::Body(body) => {
                return Some(format!(
                    "body:{}/{}",
                    self.ids.get(body.entry().as_str())?,
                    body.module()
                ));
            }
            DocId::Template(t) if t.entry_module().is_some() => {
                let (book, template, module) = t.entry_module()?;
                return Some(format!(
                    "template:{}/{template}/{module}",
                    self.ids.get(book.as_str())?
                ));
            }
            _ => {}
        }

        let (prefix, owner) = id.rsplit_once(':')?;
        let new = self.ids.get(owner)?;
        Some(format!("{prefix}:{new}"))
    }

    /// `s` with every mapped id in it replaced (an id that is the whole
    /// string, or a uuid inside a longer one) and every `@<peer>` of a
    /// mapped genesis peer moved.
    fn string(&self, s: &str) -> Option<String> {
        if let Some(new) = self.ids.get(s) {
            return Some(new.clone());
        }
        let bytes = s.as_bytes();
        let mut out = String::new();
        let mut last = 0;
        let mut i = 0;
        while i < bytes.len() {
            if (i == 0 || !is_hex(bytes[i - 1]))
                && uuid_at(&bytes[i..])
                && bytes.get(i + 36).is_none_or(|b| !is_hex(*b))
                && let Some(new) = self.ids.get(&s[i..i + 36])
            {
                out.push_str(&s[last..i]);
                out.push_str(new);
                i += 36;
                last = i;
                continue;
            }
            if bytes[i] == b'@' {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start
                    && let Ok(peer) = s[start..end].parse::<u64>()
                    && let Some(new) = self.peers.get(&peer)
                {
                    out.push_str(&s[last..start]);
                    out.push_str(&new.to_string());
                    i = end;
                    last = end;
                    continue;
                }
            }
            i += 1;
        }
        if last == 0 {
            return None;
        }
        out.push_str(&s[last..]);
        Some(out)
    }

    fn peer(&self, p: u64) -> u64 {
        self.peers.get(&p).copied().unwrap_or(p)
    }

    fn id(&self, id: &mut loro::ID) {
        id.peer = self.peer(id.peer);
    }

    fn text(&self, s: &str) -> String {
        self.string(s).unwrap_or_else(|| s.to_owned())
    }

    /// Document `id`'s changes with the ids and the genesis peer moved, as a
    /// new document. How its contents are rewritten follows its kind.
    fn doc(&self, id: &str, bytes: &[u8]) -> Result<LoroDoc> {
        if self.keep {
            let doc = LoroDoc::new();
            doc.import(bytes)
                .map_err(|e| BookFileError::Damaged(format!("{id}: {e}")))?;
            return Ok(doc);
        }
        v3::rewrite_doc(self, id, bytes)
    }
}

/// The kind of mergeable child a map slot's marker activates
/// (`ensure_mergeable_*`): its checksum names the parent and the key, so a
/// rewritten one is computed again.
fn marker_kind(v: &LoroValue) -> Option<loro::ContainerType> {
    let LoroValue::Binary(b) = v else {
        return None;
    };
    let magic = loro_common::MERGEABLE_MARKER_MAGIC;
    (b.len() == magic.len() + 4 && b.starts_with(&magic))
        .then(|| loro::ContainerType::try_from_u8(b[magic.len()]).ok())
        .flatten()
}

/// The new id of each id the book's documents name; the book's is `new` when given.
fn rewrite_for(read: &Contents, new: Option<&BookId>) -> Result<Rewrite> {
    let (_, bytes) = read.docs.last().expect("checked book document");
    let book = LoroDoc::new();
    book.import(bytes)
        .map_err(|e| BookFileError::Damaged(e.to_string()))?;
    if !dr_doc::v3::is_book_doc(&book) {
        return Err(BookFileError::Damaged(
            "archive must contain a current-format book".into(),
        ));
    }
    v3::rewrite_for(read, &book, new)
}

/// What was written so far, removed again on failure.
#[derive(Default)]
struct Written {
    docs: Vec<String>,
    assets: Vec<String>,
}

impl Written {
    fn undo(&self, lib: &Library) -> dr_store::Result<()> {
        let mut error = None;
        for id in self.docs.iter().rev() {
            if let Err(e) = lib.purge_doc(id).and_then(|()| lib.forget_purged(id)) {
                error.get_or_insert(e);
            }
        }
        for a in &self.assets {
            if let Err(e) = lib.remove_asset(a) {
                error.get_or_insert(e);
            }
        }
        error.map_or(Ok(()), Err)
    }
}

/// Imports the book in `path` into `ws` as a new book (never replacing
/// one). `progress` hears each document and asset file as it is stored.
pub fn import_book(
    ws: &Workspace,
    path: &Path,
    progress: &dyn Fn(Progress),
) -> Result<BookFileSummary> {
    let read = read_file(path)?;
    let rw = rewrite_for(&read, None)?;
    let mut summary = bring_in(ws.library(), &read, &rw, None, progress)?;
    summary.bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    Ok(summary)
}

/// Copies book `book` of the library `from` into `to` as the new book `new`: what
/// exporting it and importing the file does, without the file and its size limit. An
/// image or PDF whose file is gone from `from` stays behind; the book still names it, as
/// it did there.
///
/// Under its own id the book moves rather than multiplies: unless something else in `to`
/// has one of them, or had, every other id stays too, and what this device alone
/// remembers of it comes along ([`Library::carry_book`]): its Markdown folder, the names
/// its conversations were given, its history points.
///
/// Take a new `new` for every attempt, or `book`, and ask [`settle_copy`] about it when
/// the App stopped before this returned.
pub fn copy_book(
    from: &Library,
    book: &str,
    to: &Library,
    new: &BookId,
    progress: &dyn Fn(Progress),
) -> Result<BookFileSummary> {
    let title = v3::title(from, book)?;
    let mut docs = Vec::new();
    for id in documents_of(from, book)? {
        if let Some(bytes) = snapshot_of(from, &id)? {
            docs.push((id, bytes));
        }
    }
    let stored = from.assets_of_book(book)?;
    let with_source = with_source(&stored);
    let assets = stored
        .iter()
        .filter(|a| with_source.contains(&a.asset_id) && a.has_file())
        .map(|a| AssetFile {
            asset: a.asset_id.clone(),
            variant: a.variant,
            mime: a.mime.clone(),
            ext: a.ext.clone(),
            width: a.width,
            height: a.height,
            bytes: AssetBytes::At(a.path.clone()),
        })
        .collect();
    let read = Contents {
        book: book.to_owned(),
        title,
        docs,
        assets,
    };
    if new.as_str() == book && ids_are_free(to, &read)? {
        bring_in(to, &read, &Rewrite::keep(&read), Some(from), progress)
    } else {
        bring_in(
            to,
            &read,
            &rewrite_for(&read, Some(new))?,
            Some(from),
            progress,
        )
    }
}

/// Whether nothing in `lib` has, or had, the id of a document or a file of `read`.
fn ids_are_free(lib: &Library, read: &Contents) -> Result<bool> {
    for (id, _) in &read.docs {
        if lib.doc_info(id)?.is_some() || lib.purged(id)?.is_some() {
            return Ok(false);
        }
    }
    let gone = lib.purged_assets()?;
    for a in &read.assets {
        if lib.asset(&a.asset, a.variant)?.is_some() || gone.iter().any(|g| g.asset_id == a.asset) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What became of a [`copy_book`] into `new` that never returned: true when the whole
/// book is here. Otherwise whatever it wrote is removed.
pub fn settle_copy(lib: &Library, new: &BookId) -> Result<bool> {
    // The book document goes in last, and in two steps: its first change, then the rest.
    let first = LoroDoc::new();
    first
        .import(&dr_doc::v3::book_genesis(new))
        .map_err(|e| BookFileError::Damaged(e.to_string()))?;
    match lib.load_copy(&DocId::Book(new.clone()).to_string()) {
        Ok(doc) if doc.len_ops() > first.len_ops() => return Ok(true),
        Ok(_) | Err(dr_store::StoreError::NotFound(_)) => {}
        Err(e) => return Err(e.into()),
    }
    let assets: BTreeSet<String> = lib
        .assets_of_book(new.as_str())?
        .into_iter()
        .map(|a| a.asset_id)
        .collect();
    Written {
        docs: lib
            .docs(Some(new.as_str()), None)?
            .into_iter()
            .map(|d| d.doc_id)
            .collect(),
        assets: assets.into_iter().collect(),
    }
    .undo(lib)?;
    // The file that was being written has no row yet, only its unfinished directory.
    lib.collect_asset_garbage()?;
    Ok(false)
}

/// Stores `read` in `lib` as a new book; nothing of it stays when that fails. `from` is
/// the other library of this device it is copied from.
fn bring_in(
    lib: &Library,
    read: &Contents,
    rw: &Rewrite,
    from: Option<&Library>,
    progress: &dyn Fn(Progress),
) -> Result<BookFileSummary> {
    let new_book = rw.ids[&read.book].clone();
    // A book that is on this device already is kept whatever the account's quota is.
    let copying = from.is_some();
    // Whatever stops the App from here on, no half of it stays: the library
    // settles it when it next opens.
    lib.begin_book(&new_book)?;
    let total = read.docs.len() + read.assets.len();
    let mut written = Written::default();
    let result = (|| -> Result<()> {
        // Assets, then prose, then the book document.
        let mut by_asset: BTreeMap<&str, Vec<&AssetFile>> = BTreeMap::new();
        for a in &read.assets {
            by_asset.entry(a.asset.as_str()).or_default().push(a);
        }
        let mut done = 0;
        for (old, mut variants) in by_asset {
            let new = &rw.ids[old];
            let mut import = if copying {
                lib.begin_asset_import_unchecked(&new_book, new)?
            } else {
                lib.begin_asset_import(&new_book, new)?
            };
            // The source first: the others hang on it.
            variants.sort_by_key(|a| a.variant != Variant::Source);
            for a in variants {
                match &a.bytes {
                    AssetBytes::Read(bytes) => import.write_stored(
                        a.variant,
                        bytes,
                        &a.mime,
                        &a.ext,
                        a.width.zip(a.height),
                    )?,
                    AssetBytes::At(path) => import.copy_variant(
                        a.variant,
                        path,
                        &a.mime,
                        &a.ext,
                        a.width.zip(a.height),
                        MAX_COPY_BYTES,
                    )?,
                };
                done += 1;
                progress(Progress { done, total });
            }
            import.commit()?;
            written.assets.push(new.clone());
        }
        for (id, bytes) in &read.docs {
            let new_id = rw.doc_id(id).expect("mapped");
            let doc_id =
                DocId::parse(&new_id).map_err(|e| BookFileError::Damaged(e.to_string()))?;
            // Before the book is there for anyone to act on without it: its Markdown
            // folder would be begun again beside the old one.
            if let Some(from) = from.filter(|_| rw.keep && doc_id.kind() == DocKind::Book) {
                lib.carry_book(from, &new_book, &[SYNC_STATE_SCOPE])?;
            }
            let doc = rw.doc(id, bytes)?;
            let update = doc
                .export(ExportMode::all_updates())
                .map_err(|e| BookFileError::Damaged(e.to_string()))?;
            let genesis = match doc_id.kind() {
                DocKind::Book => dr_doc::v3::book_genesis(match &doc_id {
                    DocId::Book(b) => b,
                    _ => unreachable!(),
                }),
                DocKind::Conversation => dr_doc::conversation::genesis(match &doc_id {
                    DocId::Conversation(id) => id,
                    _ => unreachable!(),
                }),
                DocKind::Stats | DocKind::Checkpoints | DocKind::Layout => {
                    dr_doc::side::genesis(&doc_id).expect("a document beside the book")
                }
                _ => dr_doc::prose::genesis(&doc_id),
            };
            let h = lib.open_doc(
                &new_id,
                dr_store::OpenDoc::CreateIfMissing {
                    kind: doc_id.kind().prefix(),
                    book_id: Some(&new_book),
                    genesis: &move |d: &LoroDoc| {
                        d.import(&genesis)
                            .expect("dr-doc's genesis imports into an empty document");
                    },
                },
            )?;
            written.docs.push(new_id.clone());
            // Ordinary handle drop only queues Close. Even on an import or
            // compaction error, wait for this holder to finish and release its
            // slot before rollback tries to purge its document.
            let imported = h
                .import(update, dr_store::Origin::Import)
                .and_then(|_| h.compact_now());
            h.close();
            imported?;
            // The stored document is exactly the rewritten one: its genesis
            // and this build's were one and the same change.
            let stored = lib.load_copy(&new_id)?;
            if stored.len_ops() != doc.len_ops() {
                return Err(BookFileError::Damaged(format!(
                    "{id}: the first change did not line up"
                )));
            }
            done += 1;
            progress(Progress { done, total });
        }
        Ok(())
    })();
    if let Err(e) = result {
        if let Err(cleanup) = written.undo(lib) {
            return Err(BookFileError::Rollback {
                import: Box::new(e),
                cleanup,
            });
        }
        lib.finish_book(&new_book)?;
        return Err(e);
    }
    lib.finish_book(&new_book)?;
    Ok(BookFileSummary {
        book: new_book,
        title: read.title.clone(),
        documents: read.docs.len(),
        conversations: conversations(read.docs.iter().map(|(id, _)| id.as_str())),
        assets: read.assets.len(),
        bytes: 0,
        missing: Vec::new(),
        unreadable: Vec::new(),
    })
}
