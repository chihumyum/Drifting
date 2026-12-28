mod common;

use std::time::Duration;

use common::*;
use dr_doc::v3::BorrowedBookV3;
use dr_model::id::{BookId, CommentId, EntryId};
use dr_model::v3::{
    EntryTextLink, LinkedText, RichBlock, RichBlockStyle, RichListKind, RichMarks, RichRun,
    RichText,
};
use dr_workspace::commands::comment::{
    CommentBodyIn as CmdCommentBodyIn, CommentCreate, CommentCreateIn, CommentUpdate,
    CommentUpdateIn,
};
use dr_workspace::dto::{CommentBodyIn, LinkedTextIn};
use dr_workspace::{Actor, WsError};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

fn read_rich(e: &Env, book: &str, id: &str) -> RichText {
    let bid = BookId::parse(book).unwrap();
    let cid = CommentId::parse(id).unwrap();
    e.ws()
        .read_book_v3(book, move |doc, _| {
            let borrowed = BorrowedBookV3::new(doc, &bid)?;
            Ok(borrowed.view().comment_body_rich_raw(&cid))
        })
        .unwrap()
        .expect("comment rich body")
}

fn read_rich_shown(e: &Env, book: &str, id: &str, allow_auto_links: bool) -> RichText {
    let bid = BookId::parse(book).unwrap();
    let cid = CommentId::parse(id).unwrap();
    e.ws()
        .read_book_v3(book, move |doc, _| {
            let borrowed = BorrowedBookV3::new(doc, &bid)?;
            let view = borrowed.view();
            let entries: std::collections::BTreeMap<_, _> = view
                .entries_raw()
                .into_iter()
                .map(|entry| (entry.id.clone(), entry))
                .collect();
            Ok(view.read_comment_rich_body(&cid, &entries, allow_auto_links))
        })
        .unwrap()
        .expect("resolved comment rich body")
}

fn comment_row(e: &Env, book: &str, id: &str) -> Value {
    e.out("comment.list", json!({"book": book}))
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap()
        .clone()
}

fn create_entry(e: &Env, book: &str, template: &str, title: &str) -> String {
    acceptance::novel_entry(e.ws(), book, template, title, None)["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn comment_body_in_serde_disambiguation_and_conversions() {
    let _: CmdCommentBodyIn = CommentBodyIn::Plain("ok".into());

    let plain: CommentBodyIn = serde_json::from_value(json!("hello")).unwrap();
    assert_eq!(plain, CommentBodyIn::Plain("hello".into()));
    assert_eq!(plain.plain_text(), "hello");
    assert!(!plain.is_plain_empty());
    assert!(matches!(
        plain.clone().into_rich_or_linked(),
        Err(LinkedTextIn::Plain(ref s)) if s == "hello"
    ));

    let linked_minimal: CommentBodyIn = serde_json::from_value(json!({"text": "hello"})).unwrap();
    assert_eq!(
        linked_minimal,
        CommentBodyIn::Linked(LinkedText::plain("hello"))
    );
    assert_eq!(linked_minimal.plain_text(), "hello");
    assert!(!linked_minimal.is_plain_empty());

    let eid = EntryId::new_v7();
    let linked_full: CommentBodyIn = serde_json::from_value(json!({
        "text": "hello",
        "links": [{"start": 0, "end": 5, "entry": eid.as_str(), "manual": true}]
    }))
    .unwrap();
    assert_eq!(
        linked_full,
        CommentBodyIn::Linked(LinkedText {
            text: "hello".into(),
            links: vec![EntryTextLink {
                start: 0,
                end: 5,
                entry: eid,
                manual: true,
            }],
        })
    );

    let rich_empty: CommentBodyIn = serde_json::from_value(json!({"blocks": []})).unwrap();
    assert_eq!(rich_empty, CommentBodyIn::Rich(RichText::default()));
    assert_eq!(rich_empty.plain_text(), "");
    assert!(rich_empty.is_plain_empty());

    let rich: CommentBodyIn = serde_json::from_value(json!({
        "blocks": [{
            "style": {"quote": true},
            "runs": [{"text": "重点", "marks": {"bold": true}}]
        }]
    }))
    .unwrap();
    assert_eq!(
        rich,
        CommentBodyIn::Rich(RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "重点".into(),
                    marks: RichMarks {
                        bold: true,
                        ..RichMarks::default()
                    },
                }],
            }],
        })
    );
    assert_eq!(rich.plain_text(), "重点");
    assert!(!rich.is_plain_empty());
    assert!(rich.clone().into_rich_or_linked().is_ok());

    assert!(serde_json::from_value::<CommentBodyIn>(json!({})).is_err());
    assert!(
        serde_json::from_value::<CommentBodyIn>(json!({"text": "hello", "blocks": []})).is_err()
    );
    assert!(serde_json::from_value::<CommentBodyIn>(json!({"unknown": 1})).is_err());

    assert_eq!(CommentBodyIn::from("hi"), CommentBodyIn::Plain("hi".into()));
    assert_eq!(
        CommentBodyIn::from(String::from("hi")),
        CommentBodyIn::Plain("hi".into())
    );
    assert_eq!(
        CommentBodyIn::from(LinkedText::plain("hi")),
        CommentBodyIn::Linked(LinkedText::plain("hi"))
    );
    assert_eq!(
        CommentBodyIn::from(LinkedTextIn::Plain("hi".into())),
        CommentBodyIn::Plain("hi".into())
    );
    assert_eq!(
        CommentBodyIn::from(LinkedTextIn::Linked(LinkedText::plain("hi"))),
        CommentBodyIn::Linked(LinkedText::plain("hi"))
    );
    assert_eq!(
        CommentBodyIn::from(RichText::plain("hi")),
        CommentBodyIn::Rich(RichText::plain("hi"))
    );
    assert!(CommentBodyIn::Plain("  \n\t ".into()).is_plain_empty());
}

#[test]
fn rich_comment_create_lists_clean_linked_text_and_persists_full_rich_text() {
    let e = env();
    let book = e.book();
    let lin = create_entry(&e, &book, "tpl-character", "阿林");
    let bookmark = create_entry(&e, &book, "tpl-note", "书签");

    let input_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![
                    RichRun {
                        text: "书签".into(),
                        marks: RichMarks {
                            bold: true,
                            entity: Some(bookmark.clone()),
                            entity_manual: true,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "夹在阿林的".into(),
                        marks: RichMarks {
                            italic: true,
                            highlight: Some("amber".into()),
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "笔记本".into(),
                        marks: RichMarks {
                            code: true,
                            link: Some("https://example.invalid/note".into()),
                            ..RichMarks::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    list_level: 1,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "第二条".into(),
                    marks: RichMarks {
                        underline: true,
                        strike: true,
                        ..RichMarks::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "已核对".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };

    let created = e
        .ws()
        .run::<CommentCreate>(
            &Actor::User,
            CommentCreateIn {
                id: None,
                book: book.clone(),
                module: None,
                part: None,
                origin: None,
                target: None,
                block_id: None,
                range: None,
                anchor: None,
                body: CommentBodyIn::Rich(input_rich),
                author_name: None,
            },
        )
        .unwrap()
        .output
        .id;

    let listed = comment_row(&e, &book, &created);
    assert_eq!(
        listed["body"],
        json!({
            "text": "书签夹在阿林的笔记本\n第二条\n已核对",
            "links": [
                {"start": 0, "end": 2, "entry": bookmark, "manual": true},
                {"start": 4, "end": 6, "entry": lin}
            ]
        })
    );
    assert!(!listed["body"]["text"].as_str().unwrap().ends_with('\n'));

    let stored = read_rich(&e, &book, &created);
    let expected_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![
                    RichRun {
                        text: "书签".into(),
                        marks: RichMarks {
                            bold: true,
                            entity: Some(bookmark),
                            entity_manual: true,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "夹在".into(),
                        marks: RichMarks {
                            italic: true,
                            highlight: Some("amber".into()),
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "阿林".into(),
                        marks: RichMarks {
                            italic: true,
                            highlight: Some("amber".into()),
                            entity: Some(lin),
                            entity_manual: false,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "的".into(),
                        marks: RichMarks {
                            italic: true,
                            highlight: Some("amber".into()),
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "笔记本".into(),
                        marks: RichMarks {
                            code: true,
                            link: Some("https://example.invalid/note".into()),
                            ..RichMarks::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    list_level: 1,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "第二条".into(),
                    marks: RichMarks {
                        underline: true,
                        strike: true,
                        ..RichMarks::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "已核对".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };
    assert_eq!(stored, expected_rich);

    let bad_id = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle::default(),
            runs: vec![RichRun {
                text: "坏链接".into(),
                marks: RichMarks {
                    entity: Some("bad\nid".into()),
                    ..RichMarks::default()
                },
            }],
        }],
    };
    assert!(matches!(
        e.try_call("comment.create", json!({"book": book, "body": bad_id})),
        Err(WsError::Invalid(_))
    ));

    let missing_id = EntryId::new_v7();
    let missing_entry = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle::default(),
            runs: vec![RichRun {
                text: "不存在".into(),
                marks: RichMarks {
                    entity: Some(missing_id.to_string()),
                    ..RichMarks::default()
                },
            }],
        }],
    };
    assert!(matches!(
        e.try_call(
            "comment.create",
            json!({"book": book, "body": missing_entry})
        ),
        Err(WsError::NotFound { .. })
    ));
}

/// The comment editor links a name as it is typed. In the comment it is an
/// automatic link, over the words as written: an alias reads as the alias
/// (RMS-020, X-imp-1: it read as the title, was stored so by the next edit,
/// and stayed a link with the switches off). A renamed title reads anew.
#[test]
fn a_name_typed_in_a_comment_stays_as_written_and_links_by_itself() {
    let e = env();
    let book = e.book();
    let hai = create_entry(&e, &book, "tpl-character", "林海");
    e.out(
        "module.set_field",
        json!({"book": book, "entry": hai, "module": "mod-fields", "field": "aliases", "value": ["老林"]}),
    );
    e.out(
        "entry.set_auto_link",
        json!({"book": book, "id": hai, "auto_link": true}),
    );
    let run = |text: &str, manual: Option<bool>| RichRun {
        text: text.into(),
        marks: RichMarks {
            entity: manual.map(|_| hai.clone()),
            entity_manual: manual == Some(true),
            ..RichMarks::default()
        },
    };
    let body = |runs: Vec<RichRun>| {
        CommentBodyIn::Rich(RichText {
            blocks: vec![RichBlock {
                style: RichBlockStyle::default(),
                runs,
            }],
        })
    };
    let id = e.out(
        "comment.create",
        json!({"book": book, "body": body(vec![
            run("老林", Some(false)),
            run("这句太硬，", None),
            run("林海", Some(false)),
            run("不会问", None),
            run("老林", Some(true)),
        ])}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let read = |auto_links: bool| {
        let rich = read_rich_shown(&e, &book, &id, auto_links);
        let links = rich.to_linked().links;
        (
            rich.plain_text(),
            links
                .iter()
                .map(|l| (l.start, l.manual))
                .collect::<Vec<_>>(),
        )
    };
    let text = "老林这句太硬，林海不会问老林";
    let all = vec![(0, false), (7, false), (12, true)];
    assert_eq!(read(true), (text.to_owned(), all.clone()));
    assert_eq!(comment_row(&e, &book, &id)["body"]["text"], text);
    assert_eq!(
        read(false),
        (text.to_owned(), vec![(12, true)]),
        "with the author's switch off only the one picked with @ is a link"
    );

    // Renamed: the title reads as it is now, the alias as written, and an
    // edit of the comment as it reads keeps each what it was.
    e.out(
        "entry.update",
        json!({"book": book, "id": hai, "title": "林山"}),
    );
    let renamed = "老林这句太硬，林山不会问老林";
    assert_eq!(read(true), (renamed.to_owned(), all.clone()));
    let mut edited = read_rich_shown(&e, &book, &id, true);
    edited.blocks[0].runs.push(run("。", None));
    e.out(
        "comment.update",
        json!({"book": book, "id": id, "body": CommentBodyIn::Rich(edited)}),
    );
    assert_eq!(read(true), (format!("{renamed}。"), all));
    assert_eq!(
        read_rich(&e, &book, &id).plain_text(),
        format!("{renamed}。"),
        "stored as written"
    );
}

#[test]
fn formatting_only_update_commits_undoes_redoes_across_reopen_and_detects_conflict() {
    let mut e = env();
    let book = e.book();
    let cid = e.out(
        "comment.create",
        json!({"book": book, "body": "重点核对\n下一段"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let plain_rich = RichText::plain("重点核对\n下一段");
    assert_eq!(read_rich(&e, &book, &cid), plain_rich);

    let formatted = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "重点核对".into(),
                    marks: RichMarks {
                        bold: true,
                        ..RichMarks::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "下一段".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };

    let outcome = e.call(
        "comment.update",
        json!({"book": book, "id": cid, "body": formatted}),
    );
    assert_eq!(effects(&outcome), vec!["updated comment"]);
    assert_eq!(outcome["undo"][0]["command"], "comment.restore_body");
    assert!(outcome["undo"][0]["input"]["expected_rich"].is_object());
    assert!(outcome["undo"][0]["input"]["body_rich"].is_object());
    assert_eq!(read_rich(&e, &book, &cid), formatted);
    assert_eq!(
        comment_row(&e, &book, &cid)["body"]["text"],
        "重点核对\n下一段"
    );

    let noop = e.call(
        "comment.update",
        json!({"book": book, "id": cid, "body": formatted}),
    );
    assert_eq!(noop["undo"], json!([]));

    e.ws().undo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), plain_rich);

    e.ws().redo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), formatted);

    e.reopen();
    e.ws().undo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), plain_rich);

    e.ws().redo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), formatted);

    let concurrent = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "重点核对".into(),
                    marks: RichMarks {
                        italic: true,
                        ..RichMarks::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "下一段".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };
    let agent = Actor::agent("rich-conflict", 1, "comment.update");
    call(
        e.ws(),
        &agent,
        "comment.update",
        json!({"book": book, "id": cid, "body": concurrent}),
    );
    let undone = e.ws().undo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert!(undone.outcome.kept, "what the Agent wrote since stays");
    assert_eq!(undone.entry.state, "dead");
    assert_eq!(read_rich(&e, &book, &cid), concurrent);

    let legacy_cid = e.out("comment.create", json!({"book": book, "body": "旧日志"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.call(
        "comment.restore_body",
        json!({
            "book": book,
            "id": legacy_cid,
            "expected": {"text": "旧日志", "links": []},
            "body": {"text": "恢复后", "links": []}
        }),
    );
    assert_eq!(
        comment_row(&e, &book, &legacy_cid)["body"]["text"],
        "恢复后"
    );

    let bad_partial = e.try_call(
        "comment.restore_body",
        json!({
            "book": book,
            "id": legacy_cid,
            "expected": {"text": "恢复后", "links": []},
            "body": {"text": "旧日志", "links": []},
            "expected_rich": RichText::plain("恢复后"),
        }),
    );
    assert!(matches!(bad_partial, Err(WsError::Invalid(_))));
}

#[test]
fn combined_update_with_status_or_target_undoes_rich_formatting_losslessly() {
    let e = env();
    let book = e.book();
    let target_entry = create_entry(&e, &book, "tpl-character", "主角");

    let initial = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "第一版批注".into(),
                    marks: RichMarks {
                        bold: true,
                        ..RichMarks::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "待办项".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };

    let cid = e.out(
        "comment.create",
        json!({
            "book": book,
            "target": {"kind": "entry", "id": target_entry},
            "body": initial,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let edited = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle {
                list: Some(RichListKind::Ordered),
                indent: 1,
                ..RichBlockStyle::default()
            },
            runs: vec![RichRun {
                text: "第二版已处理".into(),
                marks: RichMarks {
                    italic: true,
                    strike: true,
                    ..RichMarks::default()
                },
            }],
        }],
    };
    e.ws()
        .run::<CommentUpdate>(
            &Actor::User,
            CommentUpdateIn {
                book: book.clone(),
                id: cid.clone(),
                body: Some(CommentBodyIn::Rich(edited.clone())),
                status: Some("resolved".into()),
                agent_conversation: Some(Some("conv-rich".into())),
                target: None,
            },
        )
        .unwrap();

    assert_eq!(read_rich(&e, &book, &cid), edited);
    let row = comment_row(&e, &book, &cid);
    assert_eq!(row["status"], "resolved");
    assert_eq!(row["agent_conversation"], "conv-rich");

    e.ws().undo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), initial);
    let row = comment_row(&e, &book, &cid);
    assert_eq!(row["status"], "open");
    assert!(row["agent_conversation"].is_null());

    e.ws().redo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), edited);
    let row = comment_row(&e, &book, &cid);
    assert_eq!(row["status"], "resolved");
    assert_eq!(row["agent_conversation"], "conv-rich");

    let detached_body = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle {
                quote: true,
                ..RichBlockStyle::default()
            },
            runs: vec![RichRun {
                text: "浮动化".into(),
                marks: RichMarks {
                    code: true,
                    ..RichMarks::default()
                },
            }],
        }],
    };
    e.call(
        "comment.update",
        json!({"book": book, "id": cid, "body": detached_body, "target": null}),
    );
    assert_eq!(read_rich(&e, &book, &cid), detached_body);
    assert!(comment_row(&e, &book, &cid)["target"].is_null());

    e.ws().undo_in(&Actor::User, &book, None).unwrap().unwrap();
    assert_eq!(read_rich(&e, &book, &cid), edited);
    assert_eq!(
        comment_row(&e, &book, &cid)["target"],
        json!({"kind": "entry", "id": target_entry})
    );
}

#[test]
fn plain_agent_update_and_autolink_backfill_preserve_rich_formatting_and_hidden_links() {
    let e = env();
    let book = e.book();

    let misc = e.out(
        "entry.create",
        json!({"book": book, "template": "tpl-group", "title": "杂项"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let zhong = e.out(
        "entry.create",
        json!({"book": book, "parent": misc, "template": "tpl-character", "title": "老钟"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        e.out("entry.get", json!({"book": book, "id": zhong}))["auto_link"],
        json!(false)
    );

    let initial = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![
                    RichRun {
                        text: "请核对".into(),
                        marks: RichMarks {
                            bold: true,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "老钟的证词".into(),
                        marks: RichMarks {
                            italic: true,
                            ..RichMarks::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "待确认细节".into(),
                    marks: RichMarks {
                        underline: true,
                        ..RichMarks::default()
                    },
                }],
            },
        ],
    };

    let cid = e.out("comment.create", json!({"book": book, "body": initial}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(comment_row(&e, &book, &cid)["body"]["links"], json!([]));

    e.call(
        "entry.set_auto_link",
        json!({"book": book, "id": zhong, "auto_link": true}),
    );
    assert!(e.ws().wait_for_link_backfill(WAIT));

    let listed_after_backfill = comment_row(&e, &book, &cid);
    assert_eq!(
        listed_after_backfill["body"],
        json!({
            "text": "请核对老钟的证词\n待确认细节",
            "links": [{"start": 3, "end": 5, "entry": zhong}]
        })
    );
    let rich_after_backfill = read_rich(&e, &book, &cid);
    assert_eq!(
        rich_after_backfill,
        RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        ..RichBlockStyle::default()
                    },
                    runs: vec![
                        RichRun {
                            text: "请核对".into(),
                            marks: RichMarks {
                                bold: true,
                                ..RichMarks::default()
                            },
                        },
                        RichRun {
                            text: "老钟".into(),
                            marks: RichMarks {
                                italic: true,
                                entity: Some(zhong.clone()),
                                entity_manual: false,
                                ..RichMarks::default()
                            },
                        },
                        RichRun {
                            text: "的证词".into(),
                            marks: RichMarks {
                                italic: true,
                                ..RichMarks::default()
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: true,
                        ..RichBlockStyle::default()
                    },
                    runs: vec![RichRun {
                        text: "待确认细节".into(),
                        marks: RichMarks {
                            underline: true,
                            ..RichMarks::default()
                        },
                    }],
                },
            ],
        }
    );

    let agent = Actor::agent("agent-plain-edit", 1, "comment.update");
    call(
        e.ws(),
        &agent,
        "comment.update",
        json!({
            "book": book,
            "id": cid,
            "body": "请核对老钟的证词\n待确认细节（已复核）"
        }),
    );
    let listed_after_agent = comment_row(&e, &book, &cid);
    assert_eq!(
        listed_after_agent["body"],
        json!({
            "text": "请核对老钟的证词\n待确认细节（已复核）",
            "links": [{"start": 3, "end": 5, "entry": zhong}]
        })
    );
    let rich_after_agent = read_rich(&e, &book, &cid);
    assert_eq!(rich_after_agent.blocks.len(), 2);
    assert!(rich_after_agent.blocks[0].style.quote);
    assert_eq!(
        rich_after_agent.blocks[0].runs,
        rich_after_backfill.blocks[0].runs
    );
    assert_eq!(
        rich_after_agent.blocks[1].style,
        RichBlockStyle {
            list: Some(RichListKind::Task),
            checked: true,
            ..RichBlockStyle::default()
        }
    );
    assert!(
        rich_after_agent.blocks[1].runs[0]
            .text
            .starts_with("待确认细节")
    );
    assert!(rich_after_agent.blocks[1].runs[0].marks.underline);
    assert_eq!(
        rich_after_agent.plain_text(),
        "请核对老钟的证词\n待确认细节（已复核）"
    );

    e.call("entry.trash", json!({"book": book, "id": zhong}));
    let rich_edit_while_trashed = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![
                    RichRun {
                        text: "请核对".into(),
                        marks: RichMarks {
                            bold: true,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "老钟的证词".into(),
                        marks: RichMarks {
                            italic: true,
                            ..RichMarks::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "待确认细节（补充）".into(),
                    marks: RichMarks {
                        underline: true,
                        ..RichMarks::default()
                    },
                }],
            },
        ],
    };
    e.call(
        "comment.update",
        json!({"book": book, "id": cid, "body": rich_edit_while_trashed}),
    );
    e.call("entry.restore", json!({"book": book, "id": zhong}));
    assert_eq!(
        comment_row(&e, &book, &cid)["body"],
        json!({
            "text": "请核对老钟的证词\n待确认细节（补充）",
            "links": [{"start": 3, "end": 5, "entry": zhong}]
        })
    );
    let restored_rich = read_rich(&e, &book, &cid);
    assert_eq!(restored_rich.blocks[0].runs[1].text, "老钟");
    assert!(restored_rich.blocks[0].runs[1].marks.italic);
    assert_eq!(
        restored_rich.blocks[0].runs[1].marks.entity.as_deref(),
        Some(zhong.as_str())
    );
}

#[test]
fn checklist_comment_rejects_rich_formatting_changes() {
    let e = env();
    let book = e.book();
    let ms = acceptance::novel_root(e.ws(), &book, "tpl-manuscript");
    let ch = e.out(
        "entry.create",
        json!({"book": book, "parent": ms, "template": "tpl-chapter", "title": "清单章"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.call(
        "module.set_prose",
        json!({
            "book": book,
            "owner": ch,
            "module": "mod-prose",
            "paragraphs": [{"text": "检查道具", "list": "task", "checked": false}]
        }),
    );
    let doc = format!("body:{ch}/mod-prose");
    let created = e.out("comment.project", json!({"doc": doc, "tasks": []}))["created"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(created.len(), 1);
    let cid = created[0].as_str().unwrap();

    let bold_task = RichText {
        blocks: vec![RichBlock {
            style: RichBlockStyle::default(),
            runs: vec![RichRun {
                text: "检查道具".into(),
                marks: RichMarks {
                    bold: true,
                    ..RichMarks::default()
                },
            }],
        }],
    };
    assert!(matches!(
        e.try_call(
            "comment.update",
            json!({"book": book, "id": cid, "body": bold_task})
        ),
        Err(WsError::Invalid(_))
    ));

    e.call(
        "comment.update",
        json!({
            "book": book,
            "id": cid,
            "body": RichText::plain("检查道具"),
            "status": "resolved"
        }),
    );
    assert_eq!(comment_row(&e, &book, cid)["status"], "resolved");
}

#[test]
fn rich_update_with_auto_links_off_preserves_hidden_automatic_links_without_promoting_to_manual() {
    let e = env();
    let book = e.book();
    let lin = create_entry(&e, &book, "tpl-character", "阿林");
    let su = create_entry(&e, &book, "tpl-character", "苏青");

    let initial = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..RichBlockStyle::default()
                },
                runs: vec![
                    RichRun {
                        text: "苏青".into(),
                        marks: RichMarks {
                            bold: true,
                            entity: Some(su.clone()),
                            entity_manual: true,
                            ..RichMarks::default()
                        },
                    },
                    RichRun {
                        text: "提到".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "阿林".into(),
                        marks: RichMarks {
                            italic: true,
                            ..RichMarks::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    ..RichBlockStyle::default()
                },
                runs: vec![RichRun {
                    text: "待补充".into(),
                    marks: RichMarks {
                        underline: true,
                        ..RichMarks::default()
                    },
                }],
            },
        ],
    };

    let cid = e.out("comment.create", json!({"book": book, "body": initial}))["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let created_rich = read_rich(&e, &book, &cid);
    assert_eq!(
        created_rich.blocks[0].runs[0].marks.entity.as_deref(),
        Some(su.as_str())
    );
    assert!(created_rich.blocks[0].runs[0].marks.entity_manual);
    assert_eq!(
        created_rich.blocks[0].runs[2].marks.entity.as_deref(),
        Some(lin.as_str())
    );
    assert!(!created_rich.blocks[0].runs[2].marks.entity_manual);

    e.ws().set_auto_links(false);
    assert!(!e.ws().auto_links());

    let mut display_draft = read_rich_shown(&e, &book, &cid, false);
    assert_eq!(
        display_draft.blocks[0].runs[0].marks.entity.as_deref(),
        Some(su.as_str())
    );
    assert!(display_draft.blocks[0].runs[0].marks.entity_manual);
    assert_eq!(display_draft.blocks[0].runs[2].text, "阿林");
    assert_eq!(display_draft.blocks[0].runs[2].marks.entity, None);
    assert!(!display_draft.blocks[0].runs[2].marks.entity_manual);

    display_draft.blocks[1].runs[0].text = "已补充".into();
    e.call(
        "comment.update",
        json!({"book": book, "id": cid, "body": display_draft}),
    );

    let stored_while_off = read_rich(&e, &book, &cid);
    assert_eq!(stored_while_off.blocks[0].runs[0].text, "苏青");
    assert!(stored_while_off.blocks[0].runs[0].marks.bold);
    assert_eq!(
        stored_while_off.blocks[0].runs[0].marks.entity.as_deref(),
        Some(su.as_str())
    );
    assert!(stored_while_off.blocks[0].runs[0].marks.entity_manual);
    assert_eq!(stored_while_off.blocks[0].runs[2].text, "阿林");
    assert!(stored_while_off.blocks[0].runs[2].marks.italic);
    assert_eq!(
        stored_while_off.blocks[0].runs[2].marks.entity.as_deref(),
        Some(lin.as_str())
    );
    assert!(!stored_while_off.blocks[0].runs[2].marks.entity_manual);
    assert_eq!(stored_while_off.blocks[1].runs[0].text, "已补充");
    assert!(stored_while_off.blocks[1].runs[0].marks.underline);
    assert_eq!(
        stored_while_off.blocks[1].style.list,
        Some(RichListKind::Task)
    );

    let shown_while_off = read_rich_shown(&e, &book, &cid, false);
    assert_eq!(
        shown_while_off.blocks[0].runs[0].marks.entity.as_deref(),
        Some(su.as_str())
    );
    assert_eq!(shown_while_off.blocks[0].runs[2].marks.entity, None);

    e.ws().set_auto_links(true);
    let shown_after_on = read_rich_shown(&e, &book, &cid, true);
    assert_eq!(
        shown_after_on.blocks[0].runs[0].marks.entity.as_deref(),
        Some(su.as_str())
    );
    assert!(shown_after_on.blocks[0].runs[0].marks.entity_manual);
    assert_eq!(
        shown_after_on.blocks[0].runs[2].marks.entity.as_deref(),
        Some(lin.as_str())
    );
    assert!(!shown_after_on.blocks[0].runs[2].marks.entity_manual);
    assert_eq!(
        comment_row(&e, &book, &cid)["body"],
        json!({
            "text": "苏青提到阿林\n已补充",
            "links": [
                {"start": 0, "end": 2, "entry": su, "manual": true},
                {"start": 4, "end": 6, "entry": lin}
            ]
        })
    );
}
