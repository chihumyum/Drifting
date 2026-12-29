//! RD's import rules (`kernel-v5.md` §19 「导入 0.1」): comments follow the
//! author's automatic-link setting, projected comments copy their prose line,
//! and each relation not brought over is counted once, by kind.

mod common;

use common::{v3_fixture as fixture, *};
use dr_doc::peer::random_device_peer;
use dr_doc::v3::BookDocV3;
use dr_doc::v3::novel::MOD_PROSE;
use dr_import_v1::gate::Accept;
use dr_import_v1::receipt::{self, Receipt};
use dr_import_v1::run::{self, Options, Outcome};
use dr_import_v1::v3::MappingChoices;
use dr_model::id::{BlockId, BookId, CommentId, EntryId};
use dr_model::kind::ProjectionKind;
use dr_model::v3::{
    EntryTextLink, LinkedText, RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun,
    RichText,
};
use dr_samples::v3 as adapter;
use dr_store::{Library, LibraryOptions};
use serde_json::json;

fn eid(s: &str) -> EntryId {
    EntryId::parse(s).unwrap()
}

fn link(start: usize, end: usize, entry: &str) -> EntryTextLink {
    EntryTextLink {
        start,
        end,
        entry: eid(entry),
        manual: false,
    }
}

fn import(old: &Old, auto_entity_links: bool) -> (tempfile::TempDir, Receipt, BookDocV3) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = Options::new("k3-v3-test");
    opts.v3 = MappingChoices {
        auto_entity_links,
        ..v3_choices()
    };
    opts.old_root = Some(old.root.clone());
    opts.index = false;
    opts.accept = Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported");
    };
    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    lib.close().unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    (temp, *receipt, book)
}

fn open(root: &std::path::Path) -> Library {
    let start = std::time::Instant::now();
    loop {
        match Library::open(root, LibraryOptions::new("k3-v3-test")) {
            Ok(lib) => return lib,
            Err(error)
                if error.to_string().contains("already open") && start.elapsed().as_secs() < 5 =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(error) => panic!("{error}"),
        }
    }
}

fn workspace(root: &std::path::Path) -> dr_workspace::Workspace {
    let start = std::time::Instant::now();
    loop {
        match dr_workspace::Workspace::open_dir(root, "k3-v3-test") {
            Ok(ws) => return ws,
            Err(error)
                if error.to_string().contains("already open") && start.elapsed().as_secs() < 5 =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(error) => panic!("{error}"),
        }
    }
}

fn comment_text(text: &str) -> String {
    json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":text}]}]})
        .to_string()
}

/// A note comment holding an element's name is linked when the author's
/// setting is on, and stays plain text when it is off.
#[test]
fn imported_comments_link_names_only_when_the_setting_is_on() {
    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![BLOCK_COMMENT, comment_text("引文里的阿Q要核对")],
    )
    .unwrap();
    drop(c);
    let id = CommentId::parse(BLOCK_COMMENT).unwrap();
    for (on, links) in [(true, vec![link(4, 6, ELEMENT)]), (false, vec![])] {
        let (_temp, _, book) = import(&old, on);
        assert_eq!(
            book.view().comment(&id).unwrap().body,
            LinkedText {
                text: "引文里的阿Q要核对".into(),
                links,
            },
            "auto_entity_links = {on}"
        );
    }
}

/// Checklist and marker comments take their words and links from their
/// prose line, not from the names in them, so the first projection on the
/// imported library has nothing to write.
#[test]
fn projected_comments_copy_their_line_and_the_first_projection_writes_nothing() {
    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    let element = |id: &str| json!({"type":"entityLink","attrs":{"targetKind":"element","targetId":id,"targetBlockId":null}});
    // 阿Q is an element's name, unlinked on the line; 告示 and 年纪 are
    // linked to an element the names would never give.
    let note = json!({"type":"doc","content":[{"type":"taskList","attrs":{"id":"tl"},"content":[
        {"type":"taskItem","attrs":{"id":"ti1","checked":false,"todoId":NOTE_TODO},"content":[
            {"type":"paragraph","attrs":{"id":"tp1"},"content":[{"type":"text","text":"核对阿Q的称呼"}]}]},
        {"type":"taskItem","attrs":{"id":"ti2","checked":true},"content":[
            {"type":"paragraph","attrs":{"id":"tp2"},"content":[
                {"type":"text","text":"抄录"},
                {"type":"text","text":"告示","marks":[element(fixture::ELEMENT_OTHER)]}]}]}]}]});
    c.execute(
        "UPDATE library_item SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![NOTE, note.to_string()],
    )
    .unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![NOTE_TODO, comment_text("核对阿Q的称呼")],
    )
    .unwrap();
    let chapter = CHAPTER_JSON.replacen(
        r#"{"type":"text","text":"TODO: 查一查赵太爷的年纪"}"#,
        &format!(
            r#"{{"type":"text","text":"TODO: 查一查阿Q的"}},{{"type":"text","text":"年纪","marks":[{}]}}"#,
            element(fixture::ELEMENT_OTHER)
        ),
        1,
    );
    assert_ne!(chapter, CHAPTER_JSON);
    c.execute(
        "UPDATE node_content SET content_json = ?2 WHERE node_id = ?1",
        rusqlite::params![CHAPTER, chapter],
    )
    .unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![MARKER_TODO, comment_text("查一查阿Q的年纪")],
    )
    .unwrap();
    drop(c);

    let (temp, _, book) = import(&old, true);
    let note_doc = adapter::body_id(NOTE, MOD_PROSE);
    let chapter_doc = adapter::body_id(CHAPTER, MOD_PROSE);
    let projected = |kind: ProjectionKind, doc: &dr_model::DocId, block: &str| {
        let id = CommentId::for_projection(&kind, doc, &BlockId::parse(block).unwrap());
        book.view()
            .comment_body_raw(&id)
            .expect("projected comment")
    };
    assert_eq!(
        projected(ProjectionKind::NoteTask, &note_doc, "tp1"),
        LinkedText::plain("核对阿Q的称呼")
    );
    assert_eq!(
        projected(ProjectionKind::NoteTask, &note_doc, "tp2"),
        LinkedText {
            text: "抄录告示".into(),
            links: vec![link(2, 4, fixture::ELEMENT_OTHER)],
        }
    );
    assert_eq!(
        projected(ProjectionKind::Marker, &chapter_doc, "p2"),
        LinkedText {
            text: "查一查阿Q的年纪".into(),
            links: vec![link(6, 8, fixture::ELEMENT_OTHER)],
        }
    );

    let ws = workspace(&temp.path().join("library"));
    let version =
        |ws: &dr_workspace::Workspace| ws.observe(&format!("book:{BOOK}")).unwrap().version;
    let before = version(&ws);
    for (doc, markers) in [
        (&note_doc, json!([])),
        (
            &chapter_doc,
            json!([{"block":"p2","task":"查一查阿Q的年纪"}]),
        ),
    ] {
        let out = ws
            .call(
                &dr_workspace::Actor::User,
                "comment.project",
                json!({"doc":doc.to_string(),"tasks":[],"markers":markers}),
            )
            .unwrap()["output"]
            .clone();
        assert_eq!(
            out,
            json!({"created":[],"removed":[],"waiting":[]}),
            "{doc}"
        );
    }
    assert_eq!(version(&ws), before, "the first projection writes nothing");
    ws.close();
}

/// A marker's comment brought over follows its line, unless the author gave
/// it other words in 0.1 (RMS-011).
#[test]
fn an_imported_marker_comment_follows_its_line_while_it_says_the_same() {
    let id = CommentId::for_projection(
        &ProjectionKind::Marker,
        &adapter::body_id(CHAPTER, MOD_PROSE),
        &BlockId::parse("p2").unwrap(),
    );
    for (words, follows) in [
        ("查一查赵太爷的年纪", true),
        ("赵太爷的年纪", false),
        ("第三章要用", false),
    ] {
        let old = fixture::build();
        rusqlite::Connection::open(&old.db)
            .unwrap()
            .execute(
                "UPDATE comment SET body_json = ?2 WHERE id = ?1",
                rusqlite::params![MARKER_TODO, comment_text(words)],
            )
            .unwrap();
        let (_temp, _, book) = import(&old, true);
        assert_eq!(book.view().comment(&id).unwrap().body.text, words);
        assert_eq!(book.view().comment_follows_line(&id), follows, "{words}");
    }
}

/// Each relation that does not come over is counted once, under the first of
/// its ends that cannot (the source end first); each is kept in the receipt.
#[test]
fn each_relation_not_brought_over_is_counted_once_by_kind_and_kept_in_the_receipt() {
    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();
    // An image–patch relation under an author's type: one relation, counted
    // as the image end's.
    c.execute(
        "INSERT INTO entity_relation (id, project_id, from_kind, from_id, to_kind, to_id, relation_type_id, created_at, updated_at) VALUES ('rel-image-patch', ?1, 'library_item', ?2, 'patch', ?3, ?4, ?5, ?5)",
        rusqlite::params![BOOK, IMAGE, PATCH, REL_TYPE, T0],
    )
    .unwrap();
    // A second built-in entry–entry relation (the fixture has NOTE → CHAPTER).
    let generic = format!("system:generic-association:{BOOK}");
    c.execute(
        "INSERT INTO entity_relation (id, project_id, from_kind, from_id, to_kind, to_id, relation_type_id, created_at, updated_at) VALUES ('rel-builtin-entries', ?1, 'element', ?2, 'node', ?3, ?4, ?5, ?5)",
        rusqlite::params![BOOK, ELEMENT, CHAPTER, generic, T0],
    )
    .unwrap();
    drop(c);
    let (temp, receipt, book) = import(&old, true);
    let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    let count = |code: &str| rec.notes.0.get(code).copied();
    assert_eq!(count("relation-image-end-dropped"), Some(1));
    assert_eq!(
        count("relation-patch-end-dropped"),
        Some(1),
        "rel-patch only"
    );
    assert_eq!(count("relation-todo-end-dropped"), Some(1));
    assert_eq!(count("relation-built-in-entries-dropped"), None);
    assert_eq!(count("built-in-relation-type-dropped"), Some(1));
    // X-ent-3: what the report says of it is that its relations came over.
    assert_eq!(count("built-in-relation-kept"), Some(2));
    let dropped: std::collections::BTreeMap<&str, serde_json::Value> = receipt
        .originals
        .iter()
        .filter(|(c, _, f, _)| c == "relations" && f == "dropped")
        .map(|(_, id, _, json)| (id.as_str(), serde_json::from_str(json).unwrap()))
        .collect();
    assert_eq!(
        dropped.keys().copied().collect::<Vec<_>>(),
        ["rel-2", "rel-image-patch", "rel-patch"]
    );
    assert_eq!(
        dropped["rel-image-patch"],
        json!({
            "reason":"relation-image-end-dropped","relationType":REL_TYPE,
            "from":{"kind":"library_item","id":IMAGE},"to":{"kind":"patch","id":PATCH},
            "createdAt":T0,
        })
    );
    // The author-defined pair and the grouped built-in pairs came over.
    assert_eq!(book.view().relations().len(), 2);
    let summary =
        std::fs::read_to_string(temp.path().join("library/import-v1/summary.md")).unwrap();
    assert!(
        !summary.contains("内置的「关联」下两头都是条目的关系没有导入"),
        "{summary}"
    );
    assert!(!summary.contains("内置的「关联」类型没有导入"), "{summary}");
    assert!(
        summary.contains("也叫「关联」，下面的关系都带过来了（2 处"),
        "{summary}"
    );
    assert!(
        summary.contains("一头是图片的关系没有导入（1 处"),
        "{summary}"
    );
}

#[test]
fn imported_comments_preserve_supported_rich_text_and_flag_only_unsupported() {
    let old = fixture::build();
    let rich_body = json!({
        "type": "doc",
        "content": [
            {
                "type": "paragraph",
                "content": [
                    {"type": "text", "text": "加粗", "marks": [{"type": "bold"}]},
                    {"type": "text", "text": "斜体", "marks": [{"type": "italic"}]},
                    {"type": "text", "text": "下划线", "marks": [{"type": "underline"}]},
                    {"type": "text", "text": "删除线", "marks": [{"type": "strike"}]},
                    {"type": "text", "text": "code()", "marks": [{"type": "code"}]},
                    {"type": "text", "text": "高亮", "marks": [{"type": "highlight", "attrs": {"color": "#ff0"}}]},
                    {"type": "text", "text": "外链", "marks": [{"type": "link", "attrs": {"href": "https://example.com/ref"}}]},
                    {"type": "hardBreak"},
                    {"type": "text", "text": "手链", "marks": [
                        {"type": "bold"},
                        {"type": "entityLink", "attrs": {"targetKind": "element", "targetId": fixture::ELEMENT_OTHER, "manual": true}}
                    ]},
                    {"type": "text", "text": "和"},
                    {"type": "text", "text": "阿Q", "marks": [{"type": "italic"}]},
                    {"type": "text", "text": "及"},
                    {"type": "text", "text": "缺图链", "marks": [
                        {"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": IMAGE}}
                    ]},
                    {"type": "text", "text": "与"},
                    {"type": "text", "text": "断链", "marks": [
                        {"type": "entityLink", "attrs": {"targetKind": "element", "targetId": "01900000-0000-7000-8000-000000000099", "manual": true}}
                    ]}
                ]
            },
            {
                "type": "blockquote",
                "content": [
                    {"type": "paragraph", "content": [{"type": "text", "text": "引文段落"}]}
                ]
            },
            {
                "type": "bulletList",
                "content": [
                    {
                        "type": "listItem",
                        "content": [
                            {"type": "paragraph", "content": [{"type": "text", "text": "要点一"}]},
                            {
                                "type": "orderedList",
                                "attrs": {"start": 1},
                                "content": [
                                    {
                                        "type": "listItem",
                                        "content": [
                                            {"type": "paragraph", "content": [{"type": "text", "text": "子项一"}]}
                                        ]
                                    }
                                ]
                            }
                        ]
                    }
                ]
            },
            {
                "type": "taskList",
                "content": [
                    {
                        "type": "taskItem",
                        "attrs": {"checked": true},
                        "content": [{"type": "paragraph", "content": [{"type": "text", "text": "已核对"}]}]
                    },
                    {
                        "type": "taskItem",
                        "attrs": {"checked": false},
                        "content": [{"type": "paragraph", "content": [{"type": "text", "text": "待补充"}]}]
                    }
                ]
            }
        ]
    })
    .to_string();

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![BLOCK_COMMENT, rich_body],
    )
    .unwrap();
    drop(c);

    let block_cid = CommentId::parse(BLOCK_COMMENT).unwrap();
    for auto_links in [true, false] {
        let (_temp, receipt, book) = import(&old, auto_links);
        let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
        assert_eq!(
            rec.notes.0.get("comment-body-formatting-kept-as-text"),
            None,
            "supported comment formatting must not emit fallback notice (auto_links={auto_links})"
        );
        assert!(
            !receipt::differences(rec).iter().any(|d| d
                .codes
                .iter()
                .any(|c| c == "comment-body-formatting-kept-as-text")),
            "receipt differences must not list comment-body-formatting-kept-as-text"
        );
        assert!(
            !receipt
                .originals
                .iter()
                .any(|(col, id, field, _)| col == "comments"
                    && id == BLOCK_COMMENT
                    && field == "body"),
            "supported rich comment should not be archived as lossy original"
        );

        let expected = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle::default(),
                    runs: vec![
                        RichRun {
                            text: "加粗".into(),
                            marks: RichMarks {
                                bold: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "斜体".into(),
                            marks: RichMarks {
                                italic: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "下划线".into(),
                            marks: RichMarks {
                                underline: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "删除线".into(),
                            marks: RichMarks {
                                strike: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "code()".into(),
                            marks: RichMarks {
                                code: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "高亮".into(),
                            marks: RichMarks {
                                highlight: Some("#ff0".into()),
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "外链".into(),
                            marks: RichMarks {
                                link: Some("https://example.com/ref".into()),
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "\u{2028}".into(),
                            marks: RichMarks::default(),
                        },
                        RichRun {
                            text: "手链".into(),
                            marks: RichMarks {
                                bold: true,
                                entity: Some(fixture::ELEMENT_OTHER.into()),
                                entity_manual: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "和".into(),
                            marks: RichMarks::default(),
                        },
                        RichRun {
                            text: "阿Q".into(),
                            marks: RichMarks {
                                italic: true,
                                entity: auto_links.then(|| ELEMENT.into()),
                                entity_manual: false,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "及缺图链与断链".into(),
                            marks: RichMarks::default(),
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "引文段落".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Bullet),
                        list_level: 0,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "要点一".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Ordered),
                        list_level: 1,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "子项一".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        list_level: 0,
                        checked: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "已核对".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        list_level: 0,
                        checked: false,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "待补充".into(),
                        marks: RichMarks::default(),
                    }],
                },
            ],
        };
        let actual = book
            .view()
            .comment_body_rich_raw(&block_cid)
            .expect("rich comment body");
        assert_eq!(actual, expected, "auto_links={auto_links}");
        assert_eq!(
            book.view().comment_body_raw(&block_cid).unwrap(),
            expected.to_linked(),
            "raw linked text matches rich projection (auto_links={auto_links})"
        );
        let plain_cid = CommentId::parse(COMMENT).unwrap();
        let plain_rich = book.view().comment_body_rich_raw(&plain_cid).unwrap();
        assert!(!plain_rich.has_formatting());
        assert_eq!(
            book.view().comment_body_raw(&plain_cid).unwrap(),
            LinkedText::plain("这句好")
        );
    }

    let code_comment = json!({
        "type": "doc",
        "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": "看代码：", "marks": [{"type": "bold"}]}]},
            {"type": "codeBlock", "attrs": {"language": "rust"}, "content": [{"type": "text", "text": "fn demo() {}\nlet x = 1;"}]}
        ]
    })
    .to_string();
    let table_comment = json!({
        "type": "doc",
        "content": [
            {
                "type": "table",
                "content": [
                    {
                        "type": "tableRow",
                        "content": [
                            {"type": "tableHeader", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "列一"}]}]},
                            {"type": "tableCell", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "列二"}]}]}
                        ]
                    }
                ]
            }
        ]
    })
    .to_string();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![COMMENT, code_comment],
    )
    .unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?1 WHERE id = 'region-1'",
        rusqlite::params![table_comment],
    )
    .unwrap();
    drop(c);

    let (_temp, receipt, book) = import(&old, true);
    let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    assert_eq!(
        rec.notes
            .0
            .get("comment-body-formatting-kept-as-text")
            .copied(),
        Some(2),
        "codeBlock and table comments must both emit comment-body-formatting-kept-as-text"
    );
    assert!(receipt::differences(rec).iter().any(|d| {
        d.codes
            .iter()
            .any(|c| c == "comment-body-formatting-kept-as-text")
            && d.count == 2
    }));
    for id in [COMMENT, "region-1"] {
        assert!(
            receipt
                .originals
                .iter()
                .any(|(col, oid, field, _)| col == "comments" && oid == id && field == "body"),
            "missing original JSON for unsupported comment {id}"
        );
    }

    let code_cid = CommentId::parse(COMMENT).unwrap();
    let code_rich = book.view().comment_body_rich_raw(&code_cid).unwrap();
    assert_eq!(code_rich.plain_text(), "看代码：\nfn demo() {}\nlet x = 1;");
    assert!(code_rich.blocks[0].runs[0].marks.bold);
    assert!(code_rich.blocks[1].style.is_default());
    assert!(code_rich.blocks[2].style.is_default());

    let table_cid = CommentId::parse("region-1").unwrap();
    let table_rich = book.view().comment_body_rich_raw(&table_cid).unwrap();
    assert_eq!(table_rich.plain_text(), "列一\n列二");
    assert!(!table_rich.has_formatting());
}

#[test]
fn projected_comment_with_supported_rich_formatting_records_downgrade_and_archives_json() {
    let old = fixture::build();
    let formatted_projected = json!({
        "type": "doc",
        "content": [
            {
                "type": "blockquote",
                "content": [
                    {
                        "type": "paragraph",
                        "content": [
                            {"type": "text", "text": "核对", "marks": [{"type": "bold"}]},
                            {"type": "text", "text": "称呼", "marks": [{"type": "italic"}]}
                        ]
                    }
                ]
            }
        ]
    })
    .to_string();

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE comment SET body_json = ?2 WHERE id = ?1",
        rusqlite::params![NOTE_TODO, formatted_projected],
    )
    .unwrap();
    drop(c);

    let (_temp, receipt, book) = import(&old, true);
    let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    assert_eq!(
        rec.notes
            .0
            .get("comment-body-formatting-kept-as-text")
            .copied(),
        Some(1)
    );
    assert!(receipt::differences(rec).iter().any(|d| {
        d.codes
            .iter()
            .any(|c| c == "comment-body-formatting-kept-as-text")
            && d.count == 1
    }));
    assert!(receipt.originals.iter().any(|(col, oid, field, raw)| {
        col == "comments" && oid == NOTE_TODO && field == "body" && raw == &formatted_projected
    }));

    let note_doc = adapter::body_id(NOTE, MOD_PROSE);
    let projected_cid = CommentId::for_projection(
        &ProjectionKind::NoteTask,
        &note_doc,
        &BlockId::parse("tp1").unwrap(),
    );
    let stored = book
        .view()
        .comment_body_rich_raw(&projected_cid)
        .expect("projected comment body");
    assert!(!stored.has_formatting());
}
