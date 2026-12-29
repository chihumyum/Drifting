//! Records as other devices, another App version or a damaged one would put
//! them into the feed ([`dr_sync::FakeSyncServer::insert_record`]).
#![allow(dead_code)]

use dr_store::{DocInfo, Library};
use dr_sync::FakeSyncServer;
use loro::{ExportMode, LoroDoc, VersionVector};
use serde_json::{Value, json};

pub fn vv_text(vv: &VersionVector) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(dr_store::vv::encode(vv))
}

pub fn doc_info(doc_id: &str, kind: &str, book_id: Option<&str>) -> DocInfo {
    DocInfo {
        doc_id: doc_id.into(),
        kind: kind.into(),
        book_id: book_id.map(Into::into),
    }
}

/// An `update` item without its size and digest.
pub fn update(info: &DocInfo, start: &VersionVector, end: &VersionVector) -> Value {
    let mut item = json!({
        "type": "update",
        "docId": info.doc_id,
        "kind": info.kind,
        "format": dr_workspace::sync::content_format(&info.doc_id).unwrap_or(1),
        "startVv": vv_text(start),
        "endVv": vv_text(end),
    });
    if let Some(book) = &info.book_id {
        item["bookId"] = json!(book);
    }
    item
}

pub fn doc_purge(info: &DocInfo) -> Value {
    let mut item = json!({
        "type": "docPurge",
        "docId": info.doc_id,
        "kind": info.kind,
        "purgedMs": 1,
    });
    if let Some(book) = &info.book_id {
        item["bookId"] = json!(book);
    }
    item
}

/// Everything in `doc`, put into the feed as `info`'s.
pub fn insert_doc(server: &FakeSyncServer, info: &DocInfo, doc: &LoroDoc) -> u64 {
    let item = update(info, &VersionVector::default(), &doc.oplog_vv());
    let bytes = doc.export(ExportMode::all_updates()).unwrap();
    server.insert_record(item, Some(bytes))
}

/// A small document by somebody else.
pub fn other_doc() -> LoroDoc {
    let doc = LoroDoc::new();
    doc.get_map("metadata").insert("synthetic", true).unwrap();
    doc.commit();
    doc
}

pub fn covers(have: &VersionVector, want: &VersionVector) -> bool {
    dr_store::vv::covers(have, want)
}

/// A book whose bodies hold `items` checklist items. Each is projected as a
/// change of its own writer, so its version vector names more than `items`.
pub fn checklist_book(items: usize) -> (DocInfo, Vec<u8>, VersionVector) {
    use dr_model::Origin;
    use dr_model::id::{BlockId, DocId};
    use dr_model::kind::ProjectionKind;
    use dr_model::relations::LinkedText;
    use dr_testkit::seed::{self, Preset};
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    let source = &seeded.books[0];
    let id = source.book_id().clone();
    let mut book =
        dr_doc::v3::BookDocV3::load(id.clone(), 4242, &[source.book.export_snapshot().unwrap()])
            .unwrap();
    let body = source
        .prose
        .iter()
        .map(|p| p.doc_id().clone())
        .find(|d| matches!(d, DocId::Body(_)))
        .unwrap();
    book.edit(Origin::User, |t| {
        for n in 0..items {
            let block = BlockId::parse(&format!("item{n}")).unwrap();
            let task = LinkedText::plain(format!("清单 {n}"));
            t.project_todo(&ProjectionKind::Marker, &body, &block, &task)?;
        }
        Ok::<_, dr_doc::DocError>(())
    })
    .0
    .unwrap();
    let info = doc_info(&source.book.doc_id().to_string(), "book", Some(id.as_str()));
    (info, book.export_snapshot().unwrap(), book.version())
}

/// Whether the library has all of a document that `doc` has.
pub fn has_all_of(library: &Library, doc_id: &str, doc: &LoroDoc) -> bool {
    library
        .head(doc_id)
        .unwrap()
        .is_some_and(|head| covers(&head.vv, &doc.oplog_vv()))
}

/// How many requests went to `route`.
pub fn count(server: &FakeSyncServer, route: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| r.route == route)
        .count()
}

/// One device: a library and its engine.
pub struct Device {
    pub dir: tempfile::TempDir,
    pub lib: Library,
    pub engine: dr_sync::SyncEngine,
    pub token: String,
}

pub const TOKEN: &str = "synthetic-device-token";

impl Device {
    pub fn new(server: &FakeSyncServer) -> Self {
        Self::signed_in(server.base_url(), TOKEN)
    }

    /// One on the account of `token` at any service.
    pub fn signed_in(base_url: &str, token: &str) -> Self {
        Self::at(tempfile::tempdir().unwrap(), base_url, token, "0.2.0-test")
    }

    fn at(dir: tempfile::TempDir, base_url: &str, token: &str, version: &str) -> Self {
        let lib = Library::open(
            dir.path().join("library"),
            dr_store::LibraryOptions::new(version),
        )
        .unwrap();
        let engine = dr_sync::SyncEngine::new(base_url, &lib).unwrap();
        Self {
            dir,
            lib,
            engine,
            token: token.to_owned(),
        }
    }

    /// The App quits and starts again, perhaps as another version.
    pub fn restarted(self, server: &FakeSyncServer, version: &str) -> Self {
        drop(self.engine);
        self.lib.close().unwrap();
        Self::at(self.dir, server.base_url(), &self.token, version)
    }

    pub fn sync(&mut self) -> dr_sync::SyncCycleReport {
        self.try_sync().unwrap()
    }

    pub fn try_sync(&mut self) -> Result<dr_sync::SyncCycleReport, dr_sync::SyncError> {
        self.engine.sync_once(&self.lib, &self.token)
    }

    /// Appends to a document of plain text, as one commit.
    pub fn write(&self, doc_id: &str, text: &str) {
        self.write_in(BOOK, doc_id, text).unwrap();
    }

    pub fn write_in(&self, book_id: &str, doc_id: &str, text: &str) -> dr_store::Result<()> {
        let handle = self.lib.open_doc(
            doc_id,
            dr_store::OpenDoc::CreateIfMissing {
                kind: "opaque-kind",
                book_id: Some(book_id),
                genesis: &|_| {},
            },
        )?;
        let text = text.to_owned();
        handle.write(dr_store::Origin::User, move |doc| {
            let body = doc.get_text("body");
            let _ = body.insert(body.len_unicode(), &text);
        })?;
        handle.close();
        Ok(())
    }

    /// Stores a whole document made elsewhere, as this device's own.
    pub fn store(&self, info: &DocInfo, bytes: Vec<u8>) {
        let handle = self
            .lib
            .open_doc(
                &info.doc_id,
                dr_store::OpenDoc::CreateIfMissing {
                    kind: &info.kind,
                    book_id: info.book_id.as_deref(),
                    genesis: &|_| {},
                },
            )
            .unwrap();
        handle.import(bytes, dr_store::Origin::User).unwrap();
        handle.close();
    }

    pub fn text(&self, doc_id: &str) -> Option<String> {
        let doc = self.lib.load_copy(doc_id).ok()?;
        Some(doc.get_text("body").to_string())
    }

    /// Adds an attachment of `bytes`.
    pub fn attach(&self, asset_id: &str, bytes: &[u8]) -> std::path::PathBuf {
        self.attach_to(BOOK, asset_id, bytes).unwrap()
    }

    pub fn attach_to(
        &self,
        book_id: &str,
        asset_id: &str,
        bytes: &[u8],
    ) -> dr_store::Result<std::path::PathBuf> {
        let source = self.dir.path().join("to-attach.bin");
        std::fs::write(&source, bytes).unwrap();
        let stored = self
            .lib
            .import_asset_unchecked(&dr_store::asset::SourceImport {
                book_id,
                asset_id,
                source: &source,
                mime: "application/octet-stream",
                ext: "bin",
                dimensions: None,
                limit: dr_store::asset::MAX_COPY_BYTES,
            })?;
        Ok(stored.path)
    }

    pub fn has_asset(&self, asset_id: &str) -> bool {
        self.lib
            .asset(asset_id, dr_store::asset::Variant::Source)
            .unwrap()
            .is_some()
    }

    /// What the corner of the paper shows once the cloud of the round just
    /// done has gone.
    pub fn corner(&self) -> Option<dr_sync::SyncCornerState> {
        self.engine.library_corner_state(
            u64::try_from(dr_store::now_ms()).unwrap() + dr_sync::SYNC_MARK_LEAST_MS,
        )
    }
}

pub const BOOK: &str = "b1";

/// One old library imported on each device: an import writes under peers made
/// from the document's id, so all of them have the same operations.
pub fn import_the_same(devices: &[&Device]) {
    let imported = LoroDoc::new();
    imported.set_peer_id(7).unwrap();
    imported.get_text("body").insert(0, "同一章。").unwrap();
    let bytes = imported.export(loro::ExportMode::all_updates()).unwrap();
    for device in devices {
        device.store(
            &doc_info("doc:imported", "opaque-kind", Some(BOOK)),
            bytes.clone(),
        );
    }
}

/// The seq of the newest record about `subject`.
pub fn seq_of(server: &FakeSyncServer, subject: &str) -> u64 {
    server
        .records()
        .iter()
        .rfind(|r| r.text("docId").or(r.text("assetId")) == Some(subject))
        .expect("a record")
        .seq
}
