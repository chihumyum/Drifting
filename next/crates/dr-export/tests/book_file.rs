//! Canonical archive refusal and immutable conversation payload contracts.
use std::io::Write as _;

use dr_export::book_file::{self, BookFileError};
use dr_store::Library;
use dr_store::asset::{SourceImport, Variant};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use serde_json::{Value, json};

struct Env {
    dir: tempfile::TempDir,
    ws: Workspace,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.ws.close();
    }
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().join("library"), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    Env { dir, ws }
}

fn out(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(id).collect()
}

/// The same with its picture and its PDF.
fn book_with_files(ws: &Workspace) -> String {
    let mut seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    dr_testkit::seed::with_showcase_files(&mut seed.books[0]).unwrap();
    seed.write_to(ws.library()).unwrap();
    seed.write_files_to(ws.library()).unwrap();
    seed.books[0].book_id().to_string()
}

/// Each source file of a book: its kind, its size in pixels and its bytes.
fn sources(ws: &Workspace, book: &str) -> Vec<(String, Option<u32>, Vec<u8>)> {
    let mut all: Vec<_> = ws
        .library()
        .assets_of_book(book)
        .unwrap()
        .into_iter()
        .filter(|a| a.variant == Variant::Source)
        .map(|a| (a.mime, a.width, std::fs::read(a.path).unwrap()))
        .collect();
    all.sort();
    all
}

fn book(ws: &Workspace) -> String {
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let b = &seed.books[0];
    dr_testkit::seed::write_book_v3(ws.library(), b).unwrap();
    b.book_id().to_string()
}

#[test]
fn bad_files_are_refused_and_nothing_is_written() {
    let e = env();
    let original = book(&e.ws);
    let file = e.dir.path().join("book.driftingproject");
    book_file::export_book(&e.ws, &original, &file, &|_| {}).unwrap();
    let docs = || e.ws.library().docs(None, None).unwrap().len();
    let assets =
        || std::fs::read_dir(e.dir.path().join("library").join("assets")).map_or(0, |d| d.count());
    let (docs_before, assets_before) = (docs(), assets());

    // A damaged document: one byte changed inside the zip's stored data.
    let mut bytes = std::fs::read(&file).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let start = zip.by_name("docs/0.loro").unwrap().data_start().unwrap() as usize;
    bytes[start + 4] ^= 0xff;
    let damaged = e.dir.path().join("damaged.driftingproject");
    std::fs::write(&damaged, &bytes).unwrap();
    assert!(matches!(
        book_file::import_book(&e.ws, &damaged, &|_| {}),
        Err(BookFileError::Damaged(_))
    ));

    let foreign = e.dir.path().join("notes.driftingproject");
    std::fs::write(&foreign, "just text").unwrap();
    assert!(matches!(
        book_file::import_book(&e.ws, &foreign, &|_| {}),
        Err(BookFileError::NotABook)
    ));

    // A 0.1 file: a CBOR map naming the format.
    let legacy = e.dir.path().join("old.driftingbook");
    let mut cbor = vec![0xa7, 0x66];
    cbor.extend_from_slice(b"format\x6ddrifting.book");
    std::fs::write(&legacy, &cbor).unwrap();
    assert!(matches!(
        book_file::import_book(&e.ws, &legacy, &|_| {}),
        Err(BookFileError::Legacy)
    ));

    // From a newer Drifting (6), earlier book-file formats (2, 3, 4), and
    // format 1 (legacy).
    for (version, name) in [
        (6, "newer"),
        (4, "older4"),
        (3, "older3"),
        (2, "older2"),
        (1, "legacy1"),
    ] {
        let file = e.dir.path().join(format!("{name}.driftingproject"));
        let mut w = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        w.start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(
            format!(r#"{{"format":"drifting.book","formatVersion":{version}}}"#).as_bytes(),
        )
        .unwrap();
        w.finish().unwrap();
        let refused = book_file::import_book(&e.ws, &file, &|_| {});
        match version {
            6 => assert!(matches!(refused, Err(BookFileError::Newer)), "{refused:?}"),
            1 => assert!(matches!(refused, Err(BookFileError::Legacy)), "{refused:?}"),
            _ => assert!(matches!(refused, Err(BookFileError::Older)), "{refused:?}"),
        }
    }

    assert_eq!(ids(&out(&e.ws, "book.list", json!({}))), vec![original]);
    assert_eq!((docs(), assets()), (docs_before, assets_before));
}

#[test]
fn conversation_archive_copy_preserves_immutable_payloads() {
    use dr_doc::conversation::BorrowedConversation;
    use dr_model::DocId;
    use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
    use dr_model::id::ConversationId;

    let e = env();
    let b = book(&e.ws);
    // A valid imported id may be short and collide with a schema root.
    let conversation = ConversationId::parse("entries").unwrap();
    let doc_id = DocId::Conversation(conversation.clone()).to_string();
    let genesis = dr_doc::conversation::genesis(&conversation);
    let h =
        e.ws.library()
            .open_doc(
                &doc_id,
                dr_store::OpenDoc::CreateIfMissing {
                    kind: "conversation",
                    book_id: Some(&b),
                    genesis: &move |doc| {
                        doc.import(&genesis).unwrap();
                    },
                },
            )
            .unwrap();
    let entry = ConversationEntry {
        id: "session-1:1".into(),
        session: "session-1".into(),
        turn: 1,
        kind: ConversationEntryKind::ToolResult,
        payload: json!({"book": b, "conversation": conversation.as_str(), "signature": doc_id}),
    };
    let written = entry.clone();
    h.write(dr_store::Origin::User, move |doc| {
        BorrowedConversation::new(doc, &conversation)
            .unwrap()
            .append(&written)
            .unwrap();
    })
    .unwrap();
    h.close();
    let archive = e.dir.path().join("conversation.driftingproject");
    let exported = book_file::export_book(&e.ws, &b, &archive, &|_| {}).unwrap();
    assert_eq!(exported.conversations, 1);
    let imported = book_file::import_book(&e.ws, &archive, &|_| {}).unwrap();
    let docs =
        e.ws.library()
            .docs(Some(&imported.book), Some("conversation"))
            .unwrap();
    assert_eq!(docs.len(), 1);
    assert_ne!(docs[0].doc_id, doc_id);
    let DocId::Conversation(new_id) = DocId::parse(&docs[0].doc_id).unwrap() else {
        unreachable!()
    };
    let copied = e.ws.library().load_copy(&docs[0].doc_id).unwrap();
    assert_eq!(
        BorrowedConversation::new(&copied, &new_id)
            .unwrap()
            .entries()
            .unwrap(),
        vec![entry]
    );
    assert_eq!(copied.get_text("body").len_unicode(), 0);
}

/// DZ: a project file carries the tabs and the tab the project is on.
/// 「全部」 keeps its fixed id; the other tabs get fresh ids, their mounts
/// follow the fresh entry ids, and the copy is on its own copy of the tab.
#[test]
fn tabs_and_the_selected_tab_survive_export_and_import() {
    let e = env();
    let b = book(&e.ws);
    let project = out(&e.ws, "project.get", json!({"book": b}));
    let tabs = project["tabs"].as_array().unwrap().clone();
    assert_eq!(tabs[0]["id"], "tab-all");
    let chosen = tabs[2]["id"].as_str().unwrap().to_owned();
    out(&e.ws, "tab.select", json!({"book": b, "id": chosen}));
    let file = e.dir.path().join("tabs.driftingproject");
    book_file::export_book(&e.ws, &b, &file, &|_| {}).unwrap();
    let copy = book_file::import_book(&e.ws, &file, &|_| {}).unwrap().book;
    assert_ne!(copy, b);

    let got = out(&e.ws, "project.get", json!({"book": copy}));
    let got_tabs = got["tabs"].as_array().unwrap();
    assert_eq!(got_tabs.len(), tabs.len());
    assert_eq!(got_tabs[0]["id"], "tab-all");
    let mounted = |book: &str, mount: &Value| -> Value {
        match mount["kind"].as_str().unwrap() {
            "entry" => out(
                &e.ws,
                "entry.get",
                json!({"book": book, "id": mount["entry"]}),
            )["title"]
                .clone(),
            kind => json!(kind),
        }
    };
    for (was, now) in tabs.iter().zip(got_tabs) {
        assert_eq!(mounted(&b, &was["mount"]), mounted(&copy, &now["mount"]));
        assert_eq!(now["mount_valid"], true, "{now}");
        if was["id"] != "tab-all" {
            assert_ne!(was["id"], now["id"]);
        }
    }
    assert_eq!(got["selected_tab"], got_tabs[2]["id"]);
    assert_eq!(project["selected_tab"], Value::Null);
}

/// A PDF has no size in pixels, in the library and in the file.
#[test]
fn a_book_with_a_pdf_comes_back() {
    let e = env();
    let b = book_with_files(&e.ws);
    assert!(
        sources(&e.ws, &b)
            .iter()
            .any(|(mime, width, _)| mime == "application/pdf" && width.is_none())
    );
    let file = e.dir.path().join("pdf.driftingproject");
    let written = book_file::export_book(&e.ws, &b, &file, &|_| {}).unwrap();
    assert_eq!(written.missing, Vec::<String>::new());
    let copy = book_file::import_book(&e.ws, &file, &|_| {}).unwrap().book;
    assert_eq!(sources(&e.ws, &copy), sources(&e.ws, &b));
}

/// The asset library takes a file of up to 512 MiB, so a project file does.
#[test]
fn a_picture_past_64_mib_comes_back() {
    let e = env();
    let b = book_with_files(&e.ws);
    let big = e.dir.path().join("big.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(dr_store::asset::MAX_WRITE_BYTES as u64 + 1)
        .unwrap();
    e.ws.library()
        .import_asset(&SourceImport {
            book_id: &b,
            asset_id: "big",
            source: &big,
            mime: "image/png",
            ext: "png",
            dimensions: Some((9000, 9000)),
            limit: dr_store::asset::MAX_COPY_BYTES,
        })
        .unwrap();
    let file = e.dir.path().join("big.driftingproject");
    book_file::export_book(&e.ws, &b, &file, &|_| {}).unwrap();
    let copy = book_file::import_book(&e.ws, &file, &|_| {}).unwrap().book;
    let sizes = |book: &str| -> Vec<usize> {
        sources(&e.ws, book)
            .iter()
            .map(|(_, _, b)| b.len())
            .collect()
    };
    assert_eq!(sizes(&copy), sizes(&b));
}

/// A file gone from the disk is left out and named; the rest travels.
#[test]
fn a_book_missing_a_file_exports_without_it_and_says_which() {
    let e = env();
    let b = book_with_files(&e.ws);
    let gone =
        e.ws.library()
            .assets_of_book(&b)
            .unwrap()
            .into_iter()
            .find(|a| a.mime == "application/pdf")
            .unwrap();
    std::fs::remove_file(&gone.path).unwrap();
    let file = e.dir.path().join("without.driftingproject");
    let written = book_file::export_book(&e.ws, &b, &file, &|_| {}).unwrap();
    assert_eq!(written.missing.len(), 1);
    assert!(
        written.missing[0].ends_with(".pdf"),
        "{:?}",
        written.missing
    );
    let copy = book_file::import_book(&e.ws, &file, &|_| {}).unwrap().book;
    let left = sources(&e.ws, &copy);
    assert!(!left.is_empty() && left.iter().all(|(mime, ..)| mime != "application/pdf"));
}

/// An Agent or sync writing the book while it is exported: the file holds the
/// book at one moment, with what was written by then.
#[test]
fn a_book_changed_while_it_is_exported_still_exports() {
    let e = env();
    let b = book(&e.ws);
    let file = e.dir.path().join("writing.driftingproject");
    let writes = std::cell::Cell::new(0);
    book_file::export_book(&e.ws, &b, &file, &|_| {
        if writes.get() < 3 {
            writes.set(writes.get() + 1);
            out(
                &e.ws,
                "project.update",
                json!({"book": b, "name": format!("第 {} 稿", writes.get())}),
            );
        }
    })
    .unwrap();
    assert_eq!(writes.get(), 3);
    let copy = book_file::import_book(&e.ws, &file, &|_| {}).unwrap();
    assert_eq!(copy.title, "第 3 稿");
    assert_eq!(book_file::book_title(&e.ws, &copy.book).unwrap(), "第 3 稿");
}
