use super::*;
use dr_testkit::seed::{self, Preset};
use dr_workspace::library_options;
use serde_json::json;

use crate::branch;

fn entry(session: &str, seq: u32, turn: u32, kind: &str, text: &str) -> ConversationEntry {
    ConversationEntry {
        id: format!("{session}:{seq}"),
        session: session.into(),
        turn,
        kind: ConversationEntryKind::parse(kind),
        payload: match kind {
            "user" => json!({ "text": text }),
            _ => {
                json!({"blocks":[{"kind":"text","index":0,"text":text}],"usage":{},"complete":true})
            }
        },
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    lib: Library,
    book: dr_model::id::BookId,
    id: ConversationId,
    said: Vec<ConversationEntry>,
}

/// Three questions and their answers, the first two in one session.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path(), library_options("m27-rewind")).unwrap();
    let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    seeded.write_to(&lib).unwrap();
    let book = seeded.books[0].book_id().clone();
    let id = ConversationId::new_v7();
    let genesis = dr_doc::conversation::genesis(&id);
    lib.open_doc(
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
    let said = vec![
        entry("s1", 3, 1, "user", "第一问"),
        entry("s1", 5, 1, "assistant", "第一答"),
        entry("s1", 7, 2, "user", "第二问"),
        entry("s1", 9, 2, "assistant", "第二答"),
        entry("s2", 3, 1, "user", "第三问"),
        entry("s2", 5, 1, "assistant", "第三答"),
    ];
    let f = Fixture {
        _dir: dir,
        lib,
        book,
        id,
        said,
    };
    f.say(&f.said);
    f
}

impl Fixture {
    fn say(&self, entries: &[ConversationEntry]) {
        let handle = self
            .lib
            .open_doc(
                &DocId::Conversation(self.id.clone()).to_string(),
                OpenDoc::Existing,
            )
            .unwrap();
        let (own, entries) = (self.id.clone(), entries.to_vec());
        let (written, _) = handle
            .write(Origin::User, move |doc| {
                let conversation = BorrowedConversation::new(doc, &own)?;
                for entry in &entries {
                    conversation.append(entry)?;
                }
                Ok::<_, dr_doc::DocError>(())
            })
            .unwrap();
        written.unwrap();
    }

    fn record(&self) -> Vec<ConversationEntry> {
        crate::conversation(&self.lib, &self.id).unwrap()
    }

    fn now(&self) -> Shown {
        shown(self.record())
    }
}

#[test]
fn a_rewind_keeps_the_record_and_shows_it_up_to_its_turn() {
    let f = fixture();
    rewind(&f.lib, &f.id, ("s1", 1)).unwrap();
    assert_eq!(f.record()[..6], f.said[..], "only added to");
    assert_eq!(f.record().len(), 7);
    let now = f.now();
    assert_eq!(now.entries, f.said[..2]);
    let turns = now.rewound.unwrap().turns;
    assert_eq!(turns, [("s1".to_owned(), 2), ("s2".to_owned(), 1)]);
    assert_eq!(conversation(&f.lib, &f.id).unwrap(), f.said[..2]);
    // Going on from there; what was taken back stays out.
    let next = entry("s3", 3, 1, "user", "另一问");
    f.say(std::slice::from_ref(&next));
    let now = f.now();
    assert_eq!(now.entries, [&f.said[..2], &[next][..]].concat());
    assert_eq!(now.rewound, None, "something was said since");
}

#[test]
fn a_rewind_is_taken_back_until_something_is_said() {
    let f = fixture();
    rewind(&f.lib, &f.id, ("s1", 2)).unwrap();
    let first = f.now().rewound.unwrap();
    rewind(&f.lib, &f.id, ("s1", 1)).unwrap();
    let second = f.now().rewound.unwrap();
    assert_eq!(second.turns, [("s1".to_owned(), 2)], "only its own");
    // Not one before the last.
    restore(&f.lib, &f.id, &first.id).unwrap();
    assert_eq!(f.now().entries, f.said[..2]);
    // The last one, and then the one before it.
    restore(&f.lib, &f.id, &second.id).unwrap();
    assert_eq!(f.now().entries, f.said[..4]);
    assert_eq!(f.now().rewound, Some(first.clone()));
    restore(&f.lib, &f.id, &first.id).unwrap();
    let now = f.now();
    assert_eq!((now.entries, now.rewound), (f.said.clone(), None));
    // Said something: it stays.
    rewind(&f.lib, &f.id, ("s1", 2)).unwrap();
    let rewound = f.now().rewound.unwrap();
    f.say(&[entry("s3", 3, 1, "user", "另一问")]);
    let before = f.record();
    restore(&f.lib, &f.id, &rewound.id).unwrap();
    assert_eq!(f.record(), before);
}

#[test]
fn nothing_is_written_for_the_last_turn_or_one_that_is_not_there() {
    let f = fixture();
    rewind(&f.lib, &f.id, ("s2", 1)).unwrap();
    assert_eq!(f.record(), f.said);
    assert!(rewind(&f.lib, &f.id, ("s9", 1)).is_err());
    rewind(&f.lib, &f.id, ("s1", 1)).unwrap();
    // Taken back already.
    assert!(rewind(&f.lib, &f.id, ("s2", 1)).is_err());
    assert!(rewind(&f.lib, &ConversationId::new_v7(), ("s1", 1)).is_err());
}

#[test]
fn a_branch_and_a_side_chat_know_only_what_is_still_there() {
    let f = fixture();
    rewind(&f.lib, &f.id, ("s1", 1)).unwrap();
    let branch = branch::begin(&f.lib, &f.book, &f.id, None, false).unwrap();
    let entries = crate::conversation(&f.lib, &branch).unwrap();
    assert_eq!(entries[..2], f.said[..2]);
    assert_eq!(entries.len(), 3, "and where it was begun");
    assert!(branch::begin(&f.lib, &f.book, &f.id, Some(("s2", 1)), false).is_err());
    // Where a side chat was begun stays, even when it was made an ordinary
    // conversation after what is taken back.
    let side = branch::begin(&f.lib, &f.book, &f.id, None, true).unwrap();
    let own = Fixture {
        id: side.clone(),
        ..fixture()
    };
    let own = Fixture {
        lib: f.lib.clone(),
        ..own
    };
    own.say(&[
        entry("s4", 3, 1, "user", "旁问"),
        entry("s4", 5, 1, "assistant", "旁答"),
        entry("s5", 3, 1, "user", "再问"),
    ]);
    branch::promote(&f.lib, &side).unwrap();
    rewind(&f.lib, &side, ("s4", 1)).unwrap();
    let now = own.now();
    assert_eq!(now.entries.len(), 2 + 1 + 2 + 1);
    let (_, origin) = branch::origin_of(&now.entries).unwrap();
    assert!(!origin.side && origin.promoted);
    assert_eq!(now.rewound.unwrap().turns.len(), 1);
}

#[test]
fn an_unknown_or_broken_entry_changes_nothing() {
    let said = fixture().said;
    let mark = |id: &str, payload| ConversationEntry {
        id: id.into(),
        session: "s2".into(),
        turn: 1,
        kind: ConversationEntryKind::Other(REWIND_ENTRY_KIND.into()),
        payload,
    };
    for payload in [
        json!({"version":2,"to":"s1:5","created_ms":1}),
        json!({"version":1,"created_ms":1}),
        json!({"version":1,"to":"s9:5","created_ms":1}),
        json!({"version":1,"restores":"rewind:none","created_ms":1}),
        json!("s1:5"),
    ] {
        let mut entries = said.clone();
        entries.push(mark("rewind:1", payload));
        let now = shown(entries);
        assert_eq!((now.entries, now.rewound), (said.clone(), None));
    }
}
