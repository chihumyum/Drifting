use super::*;
use dr_testkit::seed::{self, Preset};
use dr_workspace::library_options;
use serde_json::json;

fn entry(session: &str, seq: u32, turn: u32, kind: &str, payload: Value) -> ConversationEntry {
    ConversationEntry {
        id: format!("{session}:{seq}"),
        session: session.into(),
        turn,
        kind: ConversationEntryKind::parse(kind),
        payload,
    }
}

fn call(id: &str) -> Value {
    json!({"blocks":[{"kind":"tool_call","call":{"id":id,"name":"query","arguments":{}}}],"usage":{},"complete":true})
}

struct Fixture {
    _dir: tempfile::TempDir,
    lib: Library,
    book: BookId,
    other_book: BookId,
    source: ConversationId,
    entries: Vec<ConversationEntry>,
}

/// Two turns in one session, a third in another whose call has no result
/// yet, and an image in the first message.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("m27-branch")).unwrap();
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    seeded.write_to(&lib).unwrap();
    let book = seeded.books[0].book_id().clone();
    let source = ConversationId::new_v7();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(3, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let image = crate::images::put(&lib, &source, &png.into_inner()).unwrap();
    let entries = vec![
        entry(
            "s1",
            3,
            1,
            "user",
            crate::images::user_payload("第一问", &[image], &[]),
        ),
        entry("s1", 5, 1, "assistant", call("c1")),
        entry(
            "s1",
            7,
            1,
            "tool_result",
            json!({"call":"c1","status":"success","output":{}}),
        ),
        entry(
            "s1",
            9,
            2,
            "assistant",
            json!({"blocks":[{"kind":"text","index":0,"text":"第一答"}],"usage":{},"complete":true}),
        ),
        entry("s2", 3, 1, "user", json!({"text":"第二问"})),
        entry("s2", 5, 1, "assistant", call("c1")),
    ];
    write(&lib, &book, &source, &entries);
    Fixture {
        _dir: dir,
        lib,
        book,
        other_book: BookId::new_v7(),
        source,
        entries,
    }
}

fn write(lib: &Library, book: &BookId, id: &ConversationId, entries: &[ConversationEntry]) {
    let genesis = dr_doc::conversation::genesis(id);
    let handle = lib
        .open_doc(
            &DocId::Conversation(id.clone()).to_string(),
            OpenDoc::CreateIfMissing {
                kind: "conversation",
                book_id: Some(book.as_str()),
                genesis: &|doc| {
                    doc.import(&genesis).unwrap();
                },
            },
        )
        .unwrap();
    let (own, entries) = (id.clone(), entries.to_vec());
    let (written, _) = handle
        .write(Origin::User, move |doc| {
            let conversation = BorrowedConversation::new(doc, &own)?;
            for entry in &entries {
                conversation.append_indexed(&mut EntryIndex::default(), entry)?;
            }
            Ok::<_, dr_doc::DocError>(())
        })
        .unwrap();
    written.unwrap();
}

#[test]
fn a_branch_starts_with_a_copy_up_to_its_turn_and_then_its_origin() {
    let f = fixture();
    let id = begin(&f.lib, &f.book, &f.source, Some(("s1", 2)), false).unwrap();
    let entries = crate::conversation(&f.lib, &id).unwrap();
    assert_eq!(entries[..4], f.entries[..4], "copied unchanged");
    let (at, origin) = origin_of(&entries).unwrap();
    assert_eq!((at, entries.len()), (4, 5));
    assert_eq!(origin.conversation, f.source);
    assert_eq!((origin.session.as_str(), origin.turn), ("s1", 2));
    assert!(!origin.side && origin.created_ms > 0);
    // It is a conversation of the same book, and the other is as it was.
    let info = f
        .lib
        .doc_info(&DocId::Conversation(id.clone()).to_string())
        .unwrap()
        .unwrap();
    assert_eq!(
        (info.kind.as_str(), info.book_id.as_deref()),
        ("conversation", Some(f.book.as_str()))
    );
    assert_eq!(
        crate::conversation(&f.lib, &f.source).unwrap(),
        f.entries,
        "the source is untouched"
    );
    // The image goes along: its bytes are kept by conversation.
    let image = crate::images::payload_images(&entries[0].payload)[0]
        .clone()
        .unwrap();
    assert!(crate::images::read(&f.lib, &id, &image).is_some());
}

#[test]
fn a_side_chat_of_a_running_conversation_leaves_out_the_call_without_a_result() {
    let f = fixture();
    let id = begin(&f.lib, &f.book, &f.source, None, true).unwrap();
    let entries = crate::conversation(&f.lib, &id).unwrap();
    assert_eq!(entries[..5], f.entries[..5]);
    let (at, origin) = origin_of(&entries).unwrap();
    assert_eq!(at, 5);
    assert_eq!((origin.session.as_str(), origin.turn), ("s2", 1));
    assert!(origin.side);
}

#[test]
fn a_branch_of_a_branch_carries_one_origin_and_nothing_begins_from_nothing() {
    let f = fixture();
    let first = begin(&f.lib, &f.book, &f.source, Some(("s1", 2)), false).unwrap();
    let second = begin(&f.lib, &f.book, &first, None, false).unwrap();
    let entries = crate::conversation(&f.lib, &second).unwrap();
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.kind.as_str() == ORIGIN_ENTRY_KIND)
            .count(),
        1
    );
    assert_eq!(origin_of(&entries).unwrap().1.conversation, first);
    // No such turn, another book, no such conversation.
    assert!(begin(&f.lib, &f.book, &f.source, Some(("s9", 1)), false).is_err());
    assert!(begin(&f.lib, &f.other_book, &f.source, None, false).is_err());
    assert!(begin(&f.lib, &f.book, &ConversationId::new_v7(), None, true).is_err());
}

#[test]
fn a_side_chat_becomes_an_ordinary_conversation_where_it_is() {
    let f = fixture();
    let side = begin(&f.lib, &f.book, &f.source, Some(("s1", 2)), true).unwrap();
    write(
        &f.lib,
        &f.book,
        &side,
        &[entry("s3", 3, 1, "user", json!({"text":"旁问"}))],
    );
    let before = crate::conversation(&f.lib, &side).unwrap();
    promote(&f.lib, &side).unwrap();
    let entries = crate::conversation(&f.lib, &side).unwrap();
    assert_eq!(entries[..before.len()], before[..], "only added to");
    assert_eq!(entries.len(), before.len() + 1);
    let (at, origin) = origin_of(&entries).unwrap();
    assert_eq!(at, 4, "its own part begins where it did");
    assert_eq!(origin.conversation, f.source);
    assert_eq!((origin.session.as_str(), origin.turn), ("s1", 2));
    assert!(origin.promoted && !origin.side && !origin.is_branch());
    // Once; and nothing else is one to make so.
    promote(&f.lib, &side).unwrap();
    assert_eq!(crate::conversation(&f.lib, &side).unwrap(), entries);
    let branch = begin(&f.lib, &f.book, &f.source, None, false).unwrap();
    for other in [&branch, &f.source] {
        let was = crate::conversation(&f.lib, other).unwrap();
        promote(&f.lib, other).unwrap();
        assert_eq!(crate::conversation(&f.lib, other).unwrap(), was);
    }
    assert!(promote(&f.lib, &ConversationId::new_v7()).is_err());
    // A branch from one of its turns ends at that turn.
    let from = |session: &str, turn| {
        let id = begin(&f.lib, &f.book, &side, Some((session, turn)), false).unwrap();
        crate::conversation(&f.lib, &id).unwrap()
    };
    let early = from("s1", 1);
    assert_eq!(early[..3], f.entries[..3]);
    assert_eq!(early.len(), 4);
    let late = from("s3", 1);
    assert_eq!(late.len(), 6, "all of it and one origin");
    assert!(origin_of(&late).unwrap().1.is_branch());
}
