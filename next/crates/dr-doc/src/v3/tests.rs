//! Tests for the universal kernel book document (`dr-doc::v3`).

use std::collections::HashSet;

use dr_model::id::*;
use dr_model::kind::{CommentOrigin, EntityKind, ProjectionKind};
use dr_model::pos::PosKey;
use dr_model::shared::{EntityRef, KvEntry};
use dr_model::v3::*;
use dr_model::{DocId, Origin, Timestamp};

use super::novel::*;
use super::*;
use crate::prose::ProseDoc;

fn bid() -> BookId {
    BookId::parse("b-v3").unwrap()
}

fn eid(s: &str) -> EntryId {
    EntryId::parse(s).unwrap()
}

fn tid(s: &str) -> EntryTemplateId {
    EntryTemplateId::parse(s).unwrap()
}

fn mid(s: &str) -> ModuleId {
    ModuleId::parse(s).unwrap()
}

#[test]
fn book_genesis_sets_version_5_and_starts_without_relations() {
    let doc = BookDocV3::create(bid(), 1).unwrap();
    let v = doc.view();
    assert_eq!(v.meta().schema_version, 5);
    assert_eq!(v.book_id(), &bid());
    assert!(v.relation_types().is_empty());
    assert!(v.relations_raw().is_empty());
    assert!(is_book_doc(v.doc));
}

#[test]
fn novel_project_template_populates_stable_templates_roots_and_categories() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (res, committed) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = res.unwrap();
    assert!(committed.is_some());

    let v = doc.view();
    assert!(v.relation_types().is_empty());
    assert!(
        v.templates_map()
            .values()
            .flat_map(|t| &t.modules)
            .all(|module| module.kind.as_str() != "relations")
    );
    let proj = v.project();
    // Recorded as `project.create` records it: with the template's name.
    assert_eq!(proj.source, Some(novel_project_template_source()));
    assert_eq!(
        proj.source.as_ref().and_then(|s| s.name.as_deref()),
        Some(NOVEL_PROJECT_TEMPLATE_NAME)
    );
    assert_eq!(proj.agent, Some(novel_project_agent()));
    // The book reads from the root: no start.
    assert_eq!(proj.book, Some(ProjectBook::default()));
    // 「全部」 (the root, fixed id) first, then 书稿, 构想, 要素, 故事线; a tab
    // has no name of its own, it is called what it mounts.
    assert_eq!(
        proj.tabs
            .iter()
            .map(|t| (t.id.as_str(), &t.mount))
            .collect::<Vec<_>>(),
        vec![
            (ALL_TAB_ID, &TabMount::Root),
            (
                roots.tab_manuscript.as_str(),
                &TabMount::Entry {
                    entry: roots.manuscript.clone()
                }
            ),
            (
                roots.tab_ideas.as_str(),
                &TabMount::Entry {
                    entry: roots.ideas.clone()
                }
            ),
            (
                roots.tab_elements.as_str(),
                &TabMount::Entry {
                    entry: roots.elements.clone()
                }
            ),
            (
                roots.tab_storylines.as_str(),
                &TabMount::Entry {
                    entry: roots.storylines.clone()
                }
            ),
        ]
    );
    // 「全部」 is stored, not only read in.
    assert_eq!(v.stored_tabs(), proj.tabs);
    let tpls = v.templates_map();
    for id in [
        TPL_MANUSCRIPT,
        TPL_IDEAS,
        TPL_IDEA_GROUP,
        TPL_ELEMENTS,
        TPL_CATEGORY,
        TPL_GROUP,
        TPL_STORYLINES,
        TPL_STORYLINE,
        TPL_CHAPTER,
        TPL_IDEA,
        TPL_CHARACTER,
        TPL_LOCATION,
        TPL_ITEM,
        TPL_ORGANIZATION,
        TPL_ELEMENT,
        TPL_NOTE,
    ] {
        assert!(
            tpls.contains_key(&tid(id)),
            "missing built-in template {id}"
        );
    }
    assert!(!tpls.contains_key(&tid("tpl-materials")));
    assert!(!tpls.contains_key(&tid("tpl-media")));
    // One kind of template: `level` and `accept` are independent switches, and
    // every organizing template (`level == true || accept == Some(true)`)
    // carries a 「说明」 prose module that is not part of the book.
    assert!(tpls[&tid(TPL_MANUSCRIPT)].level);
    assert!(!tpls[&tid(TPL_STORYLINE)].level);
    assert_eq!(tpls[&tid(TPL_STORYLINE)].settings.accept, Some(true));
    assert_eq!(
        tpls[&tid(TPL_STORYLINE)].settings.home,
        Some(Some(roots.manuscript.clone()))
    );
    // 分组 takes no entries from elsewhere by default (kernel-v5 §16).
    assert_eq!(tpls[&tid(TPL_GROUP)].settings.accept, None);
    assert!(tpls[&tid(TPL_ACT_TRACK)].level);
    assert_eq!(tpls[&tid(TPL_ACT_TRACK)].settings.accept, Some(true));
    assert!(!tpls[&tid(TPL_CHAPTER)].level);
    for t in tpls.values() {
        let organizing = t.level || t.settings.accept == Some(true);
        let description = t.module(&mid(MOD_DESCRIPTION));
        assert_eq!(organizing, description.is_some(), "{}", t.id);
        assert_eq!(t.linkable, !organizing, "{}", t.id);
        assert!(description.is_none_or(|d| !d.config.in_book), "{}", t.id);
    }
    assert_eq!(
        tpls[&tid(TPL_CHAPTER)]
            .book_prose_modules()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        [MOD_PROSE]
    );
    // The book of a writing project is its chapters (DW, author 2026-11-15
    // night): the prose of ideas, elements and notes is outside the book
    // (their pages keep their head, which no longer follows `in_book`).
    for id in [
        TPL_IDEA,
        TPL_CHARACTER,
        TPL_LOCATION,
        TPL_ITEM,
        TPL_ORGANIZATION,
        TPL_ELEMENT,
        TPL_NOTE,
    ] {
        assert_eq!(tpls[&tid(id)].book_prose_modules().count(), 0, "{id}");
        assert!(tpls[&tid(id)].module(&mid(MOD_PROSE)).is_some(), "{id}");
    }

    // Root entries in manuscript order: 书稿, 构想, 要素, 故事线 (all fresh UUIDv7; no 素材 root).
    for id in [
        &roots.manuscript,
        &roots.ideas,
        &roots.elements,
        &roots.storylines,
        &roots.cat_character,
        &roots.cat_location,
        &roots.cat_item,
        &roots.cat_organization,
    ] {
        assert!(is_uuid_v7(id.as_str()), "expected uuidv7 root id, got {id}");
    }
    assert!(is_uuid_v7(roots.narrative_view.as_str()));
    for id in [
        &roots.tab_manuscript,
        &roots.tab_ideas,
        &roots.tab_elements,
        &roots.tab_storylines,
    ] {
        assert!(is_uuid_v7(id.as_str()), "expected uuidv7 tab id, got {id}");
    }
    assert_eq!(find_novel_roots(&v), Some(roots.clone()));
    assert_eq!(
        v.root_entry_by_template(&tid(TPL_MANUSCRIPT)).map(|e| e.id),
        Some(roots.manuscript.clone())
    );
    let top: Vec<EntryId> = v.children_of(None).into_iter().map(|e| e.id).collect();
    assert_eq!(
        top,
        vec![
            roots.manuscript.clone(),
            roots.ideas.clone(),
            roots.elements.clone(),
            roots.storylines.clone(),
        ]
    );

    // Categories under 要素 inherit auto_link = true and override default_template.
    let char_settings = v.level_settings(Some(&roots.cat_character));
    assert!(char_settings.auto_link);
    assert!(char_settings.accept);
    assert_eq!(char_settings.default_template, Some(tid(TPL_CHARACTER)));

    // Default narrative timeline view exists.
    let views = v.timeline_views();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].id, roots.narrative_view);
    assert_eq!(views[0].name, "叙事时间线");
}

/// DZ: every project has 「全部」. A template without a root tab gets it
/// stored first, under the fixed id; the structure snapshot reads the same
/// tabs as the view.
#[test]
fn applying_a_template_without_a_root_tab_stores_all_first() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let pt = ProjectTemplate {
        project: ProjectDefinition {
            tabs: vec![ProjectTab {
                id: TabId::parse("t-book").unwrap(),
                pos: Some(PosKey::first()),
                mount: TabMount::Book,
                gone_title: None,
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    doc.edit(Origin::User, |t| apply_project_template(t, &pt))
        .0
        .unwrap();
    let v = doc.view();
    let stored = v.stored_tabs();
    assert_eq!(
        stored
            .iter()
            .map(|t| (t.id.as_str(), &t.mount))
            .collect::<Vec<_>>(),
        [(ALL_TAB_ID, &TabMount::Root), ("t-book", &TabMount::Book)]
    );
    assert_eq!(v.project().tabs, stored);
    assert_eq!(v.structure_snapshot().project().tabs, stored);
}

#[test]
fn entries_tree_fields_kv_and_read_tolerances_round_trip() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();

    // Create a sub-group under 人物, two characters inside it, and two chapters under 书稿.
    let (r, _) = doc.edit(Origin::User, |t| {
        t.entries().create(
            &eid("grp-protagonists"),
            Some(&roots.cat_character),
            "主角们",
            Some(&tid(TPL_GROUP)),
            true,
        )?;
        let c1 = t.entries().create(
            &eid("char-1"),
            Some(&eid("grp-protagonists")),
            "林凯",
            Some(&tid(TPL_CHARACTER)),
            false,
        )?;
        // Made in 人物, they start linked (`entry.create` takes the
        // category's default; written here directly, the switch is set).
        c1.created_at(Some(Timestamp(100)))?
            .auto_link(true)?
            .set_field(
                &mid(MOD_FIELDS),
                "aliases",
                Some(&FieldValue::List(vec!["阿凯".to_string()])),
            )?
            .set_field(
                &mid(MOD_FIELDS),
                "summary",
                Some(&FieldValue::Text("守塔人".into())),
            )?
            .put_kv(
                &mid(MOD_KV),
                &KvEntry {
                    id: KvEntryId::parse("kv-1").unwrap(),
                    key: "年龄".into(),
                    value: "27".into(),
                    pos: Some(PosKey::first()),
                },
            )?
            .mark(Some("🧭"))?;

        // Colliding auto-link leaf created later.
        let c2 = t.entries().create(
            &eid("char-2"),
            Some(&eid("grp-protagonists")),
            "阿凯",
            Some(&tid(TPL_CHARACTER)),
            false,
        )?;
        c2.created_at(Some(Timestamp(200)))?.auto_link(true)?;

        // Two chapters under 书稿.
        t.entries().create(
            &eid("ch-1"),
            Some(&roots.manuscript),
            "第一章",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        t.entries().create(
            &eid("ch-2"),
            Some(&roots.manuscript),
            "第二章",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        t.entries().move_before(&eid("ch-2"), &eid("ch-1"))?;
        Ok(())
    });
    r.unwrap();

    let v = doc.view();
    // Group under 人物 inherits auto_link = true (what is made there starts
    // linked) and default_template = tpl-character.
    let grp_settings = v.level_settings(Some(&eid("grp-protagonists")));
    assert!(grp_settings.auto_link);
    assert_eq!(grp_settings.default_template, Some(tid(TPL_CHARACTER)));

    // Auto-link conflict detected between char-1 ("阿凯" alias) and char-2 ("阿凯" title).
    assert_eq!(
        v.autolink_name_conflicts(),
        vec![(eid("char-2"), eid("char-1"))]
    );

    // Chapters under 书稿 reflect move_before order in the book sequence;
    // 书稿 itself has no book prose.
    let structure = v.structure_snapshot();
    let with_prose: Vec<(EntryId, bool)> = structure
        .book_sequence()
        .into_iter()
        .filter(|e| e.entry.parent.is_none() || !e.prose.is_empty())
        .map(|e| (e.entry.id.clone(), !e.prose.is_empty()))
        .take(3)
        .collect();
    assert_eq!(
        with_prose,
        vec![
            (roots.manuscript.clone(), false),
            (eid("ch-2"), true),
            (eid("ch-1"), true)
        ]
    );

    // Field values, kv rows and entry mark round-trip.
    let char1 = v.entry(&eid("char-1")).unwrap();
    assert_eq!(
        char1.fields[&mid(MOD_FIELDS)]["summary"],
        FieldValue::Text("守塔人".into())
    );
    assert_eq!(char1.kv[&mid(MOD_KV)][0].key, "年龄");
    assert_eq!(char1.mark.as_deref(), Some("🧭"));
}

#[test]
fn timeline_view_requires_lane_membership_and_prose_ownership_works() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();

    let (r, _) = doc.edit(Origin::User, |t| {
        t.entries().create(
            &eid("sl-main"),
            Some(&roots.storylines),
            "主线",
            Some(&tid(TPL_STORYLINE)),
            false,
        )?;
        t.entries().create(
            &eid("ch-1"),
            Some(&roots.manuscript),
            "第一章",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        t.entries().create(
            &eid("ch-2"),
            Some(&roots.manuscript),
            "第二章",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        // sl-main lives in 故事线, the level the narrative view binds, so it
        // is its lane; place both ch-1 and ch-2, but only give ch-1
        // membership in sl-main.
        t.put_membership(
            &eid("sl-main"),
            &eid("ch-1"),
            Some(&PosKey::first()),
            Some(Timestamp(10)),
        )?;
        let tv = t.timeline_view(&roots.narrative_view)?;
        tv.put_placement(&eid("ch-1"), 100.0, Some(20.0))?
            .put_placement(&eid("ch-2"), 200.0, None)?
            .put_pin(&TimelinePin {
                id: TimePinId::parse("pin-1").unwrap(),
                at: 100.0,
                span: None,
                label: "开幕".into(),
                color: None,
                row: None,
                entry: Some(eid("ch-1")),
            })?;
        Ok(())
    });
    r.unwrap();

    let v = doc.view();
    let tv = v.timeline_view(&roots.narrative_view).unwrap();
    assert_eq!(v.timeline_view_lanes(&tv), vec![eid("sl-main")]);
    // ch-2 has no membership in sl-main, so V3-TIMELINE-PLACEMENT-IN-LANE hides its placement!
    assert_eq!(tv.placements.len(), 1);
    assert_eq!(tv.placements[0].entry, eid("ch-1"));
    assert_eq!(tv.pins.len(), 1);

    // Prose ownership: body:<entry>/<module>, template:<book>/<tpl>/<mod>.
    let ch_body = DocId::parse("body:ch-1/mod-prose").unwrap();
    let sl_about = DocId::parse("body:sl-main/mod-description").unwrap();
    let orphan_body = DocId::parse("body:missing/mod-prose").unwrap();
    let tpl_doc = DocId::parse("template:b-v3/tpl-chapter/mod-prose").unwrap();
    let other_book_tpl = DocId::parse("template:other-book/tpl-chapter/mod-prose").unwrap();
    assert!(v.owns_prose(&ch_body));
    assert!(v.owns_prose(&sl_about));
    assert!(!v.owns_prose(&orphan_body));
    assert!(v.owns_prose(&tpl_doc));
    assert!(!v.owns_prose(&other_book_tpl));
    assert!(!v.owns_prose(&DocId::parse("material:m1").unwrap()));

    // ProseDoc can open both body: and v3 template: document IDs.
    let mut p = ProseDoc::create(ch_body.clone(), 2).unwrap();
    let (pr, _) = p.edit(Origin::User, |pt| pt.insert_paragraphs(0, "正文第一段"));
    pr.unwrap();
    assert_eq!(p.view().plain_text(), "正文第一段\n");
}

#[test]
fn entry_snapshot_and_restore_round_trip() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();

    let (r, _) = doc.edit(Origin::User, |t| {
        let w = t.entries().create(
            &eid("ch-1"),
            Some(&roots.manuscript),
            "初稿标题",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        w.set_field(
            &mid(MOD_FIELDS),
            "summary",
            Some(&FieldValue::Text("初稿梗概".into())),
        )?;
        Ok(())
    });
    r.unwrap();

    let at_v1 = doc.frontiers();
    let snap_bytes = doc.export_snapshot().unwrap();

    // Mutate title and summary.
    let (r, _) = doc.edit(Origin::User, |t| {
        let w = t.entries().entry(&eid("ch-1"))?;
        w.title("改后标题")?.set_field(
            &mid(MOD_FIELDS),
            "summary",
            Some(&FieldValue::Text("改后梗概".into())),
        )?;
        Ok(())
    });
    r.unwrap();
    assert_eq!(doc.view().entry(&eid("ch-1")).unwrap().title, "改后标题");

    // Load historical reader at `at_v1` and restore entry ch-1.
    let reader_at = BookReaderV3::load_at(bid(), &[snap_bytes], &at_v1).unwrap();
    let entry_snap = reader_at.view().entry_snapshot(&eid("ch-1")).unwrap();
    let (r, _) = doc.edit(Origin::User, |t| t.restore_entry(&eid("ch-1"), &entry_snap));
    r.unwrap();

    let restored = doc.view().entry(&eid("ch-1")).unwrap();
    assert_eq!(restored.title, "初稿标题");
    assert_eq!(
        restored.fields[&mid(MOD_FIELDS)]["summary"],
        FieldValue::Text("初稿梗概".into())
    );
}

#[test]
fn novel_roots_are_found_by_template_after_renaming() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();
    doc.edit(Origin::User, |t| {
        t.entries()
            .entry(&roots.manuscript)?
            .title("Renamed manuscript")?;
        t.entries()
            .entry(&roots.cat_character)?
            .title("Renamed people")?;
        Ok(())
    })
    .0
    .unwrap();
    assert_eq!(find_novel_roots(&doc.view()), Some(roots));
}

#[test]
fn structure_snapshot_is_explicit_and_fresh_after_pending_writes_import_and_checkout() {
    let mut doc = BookDocV3::create(bid(), 41).unwrap();
    let roots = doc
        .edit(Origin::User, apply_novel_project_template)
        .0
        .unwrap();
    doc.edit(Origin::User, |t| {
        let view = t.view();
        let before = view.structure_snapshot();
        t.entries().create(
            &eid("new"),
            Some(&roots.manuscript),
            "Before",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        let pending = view.doc.get_pending_txn_len();
        assert!(pending > 0);
        let after = view.structure_snapshot();
        assert_eq!(
            view.doc.get_pending_txn_len(),
            pending,
            "reading cannot commit pending writes"
        );
        assert!(before.entry(&eid("new")).is_none());
        assert_eq!(after.entry(&eid("new")).unwrap().title, "Before");
        t.entries().entry(&eid("new"))?.title("After")?;
        assert_eq!(
            view.structure_snapshot().entry(&eid("new")).unwrap().title,
            "After"
        );
        assert_eq!(after.entry(&eid("new")).unwrap().title, "Before");
        Ok(())
    })
    .0
    .unwrap();
    let old = doc.frontiers();
    let mut remote = BookDocV3::load(bid(), 42, &[doc.export_snapshot().unwrap()]).unwrap();
    remote
        .edit(Origin::User, |t| {
            t.entries().entry(&eid("new"))?.title("Imported")?;
            Ok(())
        })
        .0
        .unwrap();
    let reader = doc.reader();
    let view = reader.view();
    let before = view.structure_snapshot();
    doc.import(
        &remote.export_updates_since(&doc.version()).unwrap(),
        Origin::User,
    )
    .unwrap();
    assert_eq!(
        view.structure_snapshot().entry(&eid("new")).unwrap().title,
        "Imported"
    );
    assert_eq!(before.entry(&eid("new")).unwrap().title, "After");
    // The same live view sees checkout changes; old immutable snapshots stay put.
    view.doc.checkout(&old).unwrap();
    assert_eq!(
        view.structure_snapshot().entry(&eid("new")).unwrap().title,
        "After"
    );
    view.doc.try_checkout_to_latest().unwrap();
    assert_eq!(
        view.structure_snapshot().entry(&eid("new")).unwrap().title,
        "Imported"
    );
    let other = BookDocV3::create(BookId::parse("other").unwrap(), 43).unwrap();
    assert!(
        other
            .view()
            .structure_snapshot()
            .entry(&eid("new"))
            .is_none()
    );
}

#[test]
fn structure_snapshot_matches_live_read_tolerances_and_order() {
    let mut doc = BookDocV3::create(bid(), 44).unwrap();
    let roots = doc
        .edit(Origin::User, apply_novel_project_template)
        .0
        .unwrap();
    doc.edit(Origin::User, |t| {
        t.entries()
            .create(
                &eid("a"),
                Some(&roots.cat_character),
                "Same",
                Some(&tid(TPL_CHARACTER)),
                false,
            )?
            .created_at(Some(Timestamp(1)))?
            .auto_link(true)?;
        t.entries()
            .create(
                &eid("b"),
                Some(&roots.cat_character),
                "Same",
                Some(&tid(TPL_CHARACTER)),
                false,
            )?
            .created_at(Some(Timestamp(2)))?
            .auto_link(true)?;
        t.entries()
            .create(
                &eid("dead"),
                Some(&roots.cat_character),
                "Hidden",
                Some(&tid(TPL_CHARACTER)),
                false,
            )?
            .deleted_at(Some(Timestamp(3)))?;
        // A merged child under a leaf is lifted, retaining the stored tree parent.
        t.entries()
            .create(&eid("lifted"), Some(&eid("a")), "Lifted", None, false)?;
        t.entries().create(
            &eid("unknown"),
            None,
            "Unknown",
            Some(&tid("missing-template")),
            false,
        )?;
        t.entries().move_before(&eid("b"), &eid("a"))?;
        t.put_membership(
            &roots.cat_character,
            &eid("unknown"),
            Some(&PosKey::first()),
            None,
        )?;
        t.put_membership(
            &roots.cat_character,
            &eid("a"),
            Some(&PosKey::first()),
            None,
        )?;
        t.put_membership(&roots.cat_character, &eid("dead"), None, None)?;
        t.put_membership(&eid("missing-host"), &eid("a"), None, None)?;
        Ok(())
    })
    .0
    .unwrap();
    let v = doc.view();
    let snapshot = v.structure_snapshot();
    assert_eq!(snapshot.entries().cloned().collect::<Vec<_>>(), v.entries());
    assert_eq!(snapshot.templates_map(), &v.templates_map());
    assert_eq!(snapshot.memberships(), v.memberships());
    assert_eq!(
        snapshot.entry(&eid("b")).unwrap().name_conflict,
        Some(eid("a"))
    );
    assert_eq!(
        snapshot.effective_parent(&eid("lifted")),
        Some(&roots.cat_character)
    );
    assert_eq!(
        snapshot
            .children_of(Some(&roots.cat_character))
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>(),
        vec![eid("b"), eid("a"), eid("lifted")]
    );
    for parent in std::iter::once(None).chain(v.entries().into_iter().map(|e| Some(e.id))) {
        assert_eq!(
            snapshot
                .children_of(parent.as_ref())
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            v.children_of(parent.as_ref())
        );
        if let Some(id) = parent {
            assert_eq!(
                snapshot.effective_parent(&id).cloned(),
                v.effective_parent(&id)
            );
            if let Some(settings) = snapshot.level_settings(&id) {
                assert_eq!(settings.settings, v.level_settings(Some(&id)));
            }
            assert_eq!(
                snapshot
                    .members_of(&id)
                    .into_iter()
                    .map(|e| e.id.clone())
                    .collect::<Vec<_>>(),
                v.memberships_of_host(&id)
                    .iter()
                    .map(|m| m.member.clone())
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn structure_snapshot_keeps_duplicate_tree_ids_and_domain_cycle_tolerance() {
    let doc = BookDocV3::create(bid(), 45).unwrap();
    let tree = doc.inner.core.doc.get_tree(crate::schema::book_v3::ENTRIES);
    tree.enable_fractional_index(0);
    let node = |id: &str, parent: Option<loro::TreeID>| {
        let n = tree.create(parent).unwrap();
        let meta = tree.get_meta(n).unwrap();
        meta.insert("id", id).unwrap();
        meta.insert("title", id).unwrap();
        n
    };
    let kept = node("shared", None);
    let copy = node("shared", None);
    // `shared` holds entries: its switch is on (on both copies).
    for n in [kept, copy] {
        tree.get_meta(n).unwrap().insert("level", true).unwrap();
    }
    node("child-one", Some(kept));
    node("child-two", Some(copy));
    // Loro's tree is acyclic, but canonical domain IDs can form a cycle.
    let x = node("x", None);
    let y = node("y", None);
    let x_copy = node("x", None);
    let y_copy = node("y", None);
    tree.mov(x, Some(y_copy)).unwrap();
    tree.mov(y, Some(x_copy)).unwrap();
    let live = doc.view();
    let snapshot = live.structure_snapshot();
    assert_eq!(
        snapshot.entries().cloned().collect::<Vec<_>>(),
        live.entries()
    );
    assert_eq!(
        snapshot.entries().map(|e| e.id.clone()).collect::<Vec<_>>(),
        vec![eid("shared"), eid("child-one"), eid("child-two")]
    );
    assert!(snapshot.entry(&eid("x")).is_none());
    assert!(snapshot.entry(&eid("y")).is_none());
    assert_eq!(snapshot.children_of(Some(&eid("shared"))).len(), 2);
}

#[test]
fn field_def_default_value_round_trips_through_loro_and_omits_null() {
    let mut doc = BookDocV3::create(bid(), 46).unwrap();
    let p0 = PosKey::parse("a0").unwrap();
    let p1 = PosKey::parse("a1").unwrap();
    let p2 = PosKey::parse("a2").unwrap();
    let p3 = PosKey::parse("a3").unwrap();
    let p4 = PosKey::parse("a4").unwrap();
    let tpl = EntryTemplate {
        id: tid("tpl-char"),
        name: "人物".into(),
        mark: None,
        color: None,
        agent: None,
        modules: vec![ModuleSpec {
            id: mid("mod-fields"),
            kind: ModuleKind::Fields,
            name: "字段".into(),
            pos: Some(p0.clone()),
            config: ModuleConfig {
                defs: vec![
                    FieldDef {
                        id: "origin".into(),
                        name: "出身".into(),
                        field_type: FieldType::Text,
                        options: vec![],
                        target_template: None,
                        pos: Some(p0),
                        default_value: Some(FieldValue::Text("未庄".into())),
                    },
                    FieldDef {
                        id: "age".into(),
                        name: "年龄".into(),
                        field_type: FieldType::Number,
                        options: vec![],
                        target_template: None,
                        pos: Some(p1),
                        default_value: Some(FieldValue::Number(25.0)),
                    },
                    FieldDef {
                        id: "tags".into(),
                        name: "标签".into(),
                        field_type: FieldType::MultiSelect,
                        options: vec!["短工".into(), "闲人".into()],
                        target_template: None,
                        pos: Some(p2),
                        default_value: Some(FieldValue::List(vec!["短工".into(), "闲人".into()])),
                    },
                    FieldDef {
                        id: "empty".into(),
                        name: "备注".into(),
                        field_type: FieldType::Text,
                        options: vec![],
                        target_template: None,
                        pos: Some(p3),
                        default_value: None,
                    },
                    FieldDef {
                        id: "nullish".into(),
                        name: "空值".into(),
                        field_type: FieldType::Text,
                        options: vec![],
                        target_template: None,
                        pos: Some(p4),
                        default_value: Some(FieldValue::Null),
                    },
                ],
                ..ModuleConfig::default()
            },
            agent: None,
        }],
        level: false,
        linkable: true,
        settings: LevelSettingsOverride::default(),
        verbs: Vec::new(),
        deleted_at: None,
    };
    doc.edit(Origin::User, |t| {
        t.template(&tpl.id)?.set_full(&tpl)?;
        Ok(())
    })
    .0
    .unwrap();
    let snapshot = doc.export_snapshot().unwrap();
    let reopened = BookDocV3::load(bid(), 47, &[snapshot]).unwrap();
    let defs = &reopened.view().template(&tid("tpl-char")).unwrap().modules[0]
        .config
        .defs;
    assert_eq!(defs[0].default_value, Some(FieldValue::Text("未庄".into())));
    assert_eq!(defs[1].default_value, Some(FieldValue::Number(25.0)));
    assert_eq!(
        defs[2].default_value,
        Some(FieldValue::List(vec!["短工".into(), "闲人".into()]))
    );
    assert_eq!(defs[3].default_value, None);
    assert_eq!(defs[4].default_value, None);
}

/// A template's fields were one list before each became a record of its own.
/// Such a book reads as it did, the next change to the template stores them
/// apart, and a state from before that change can be brought back and
/// changed again.
#[test]
fn a_field_list_stored_as_one_value_reads_and_is_stored_apart_by_the_next_change() {
    use crate::nested::Nested as _;
    use loro::LoroValue;
    let mut doc = BookDocV3::create(bid(), 48).unwrap();
    let id = tid("tpl-char");
    let field = |id: &str, name: &str, pos: &str| FieldDef {
        id: id.into(),
        name: name.into(),
        field_type: FieldType::Select,
        options: vec!["甲".into(), "乙".into()],
        target_template: None,
        pos: PosKey::parse(pos).ok(),
        default_value: Some(FieldValue::Text("乙".into())),
    };
    let (first, second) = (field("kin", "亲属", "a0"), field("home", "籍贯", "a1"));
    let fields = |doc: &BookDocV3| -> Vec<FieldDef> {
        doc.view().template(&id).unwrap().modules[0]
            .config
            .defs
            .clone()
    };
    let stored = |doc: &BookDocV3| {
        doc.view()
            .record_state(
                &record::RecordKeyV3::record(CollectionV3::Templates, "tpl-char").at([
                    "modules",
                    "mod-fields",
                    "config",
                    "defs",
                ]),
            )
            .value
    };
    let with = |defs: Vec<FieldDef>| ModuleSpec {
        id: mid("mod-fields"),
        kind: ModuleKind::Fields,
        name: "字段".into(),
        pos: PosKey::parse("a0").ok(),
        config: ModuleConfig {
            defs,
            ..ModuleConfig::default()
        },
        agent: None,
    };
    let put = |doc: &mut BookDocV3, defs: Vec<FieldDef>| {
        doc.edit(Origin::User, |t| {
            t.template(&id)?.name("人物")?.put_module(&with(defs))?;
            Ok(())
        })
        .0
        .unwrap();
    };
    put(&mut doc, vec![]);
    doc.edit(Origin::User, |t| {
        let old: LoroValue = [&second, &first]
            .map(|f| {
                LoroValue::from(std::collections::HashMap::from([
                    ("id".to_owned(), LoroValue::from(f.id.as_str())),
                    ("name".to_owned(), f.name.as_str().into()),
                    ("field_type".to_owned(), f.field_type.as_str().into()),
                    ("options".to_owned(), f.options.clone().into()),
                    ("default_value".to_owned(), "乙".into()),
                    ("pos".to_owned(), f.pos.as_ref().unwrap().as_str().into()),
                ]))
            })
            .to_vec()
            .into();
        let config = ["tpl-char", "modules", "mod-fields", "config"]
            .into_iter()
            .try_fold(
                t.view.doc.get_map(crate::schema::book_v3::TEMPLATES),
                |map, key| map.nested(key),
            )?;
        config.insert("defs", old)?;
        Ok(())
    })
    .0
    .unwrap();
    assert!(stored(&doc).is_array());
    assert_eq!(fields(&doc), [first.clone(), second.clone()]);
    let before = doc
        .view()
        .map_snapshot(CollectionV3::Templates, "tpl-char")
        .unwrap();

    let renamed = FieldDef {
        name: "故乡".into(),
        default_value: None,
        ..second.clone()
    };
    put(&mut doc, vec![first.clone(), renamed.clone()]);
    assert!(stored(&doc)["home"]["name"] == "故乡", "{}", stored(&doc));
    assert_eq!(fields(&doc), [first.clone(), renamed.clone()]);

    doc.edit(Origin::User, |t| {
        t.restore_map_snapshot(CollectionV3::Templates, "tpl-char", Some(&before))
    })
    .0
    .unwrap();
    assert_eq!(fields(&doc), [first.clone(), second]);
    let after = doc
        .view()
        .map_snapshot(CollectionV3::Templates, "tpl-char")
        .unwrap();
    put(&mut doc, vec![first.clone()]);
    assert_eq!(fields(&doc), std::slice::from_ref(&first));
    put(&mut doc, vec![first.clone(), renamed.clone()]);
    let apart = doc
        .view()
        .map_snapshot(CollectionV3::Templates, "tpl-char")
        .unwrap();
    for (saved, want) in [(after, 2), (apart, 2)] {
        doc.edit(Origin::User, |t| {
            t.restore_map_snapshot(CollectionV3::Templates, "tpl-char", Some(&saved))
        })
        .0
        .unwrap();
        assert_eq!(fields(&doc).len(), want);
    }
    assert_eq!(fields(&doc), [first, renamed]);
}

/// A novel book in which entries own every kind of record: patches, a plot
/// grid, memberships (one with a host that does not exist, one that names its
/// member only in a field) and relations independent of entry checkpoints.
fn book_with_owned_records() -> (BookDocV3, NovelRootEntries) {
    let mut doc = BookDocV3::create(bid(), 51).unwrap();
    let roots = doc
        .edit(Origin::User, apply_novel_project_template)
        .0
        .unwrap();
    let patch = |s: &str| PatchId::parse(s).unwrap();
    let relation = |s: &str| RelationId::parse(s).unwrap();
    doc.edit(Origin::User, |t| {
        t.entries().create(
            &eid("grp"),
            Some(&roots.cat_character),
            "主角们",
            Some(&tid(TPL_GROUP)),
            true,
        )?;
        for (id, title) in [("char-a", "林凯"), ("char-b", "苏晚")] {
            t.entries()
                .create(
                    &eid(id),
                    Some(&eid("grp")),
                    title,
                    Some(&tid(TPL_CHARACTER)),
                    false,
                )?
                .created_at(Some(Timestamp(100)))?
                .set_field(
                    &mid(MOD_FIELDS),
                    "summary",
                    Some(&FieldValue::Text(format!("{title}的梗概"))),
                )?;
        }
        for (id, title) in [("ch-1", "第一章"), ("ch-2", "第二章"), ("ch-3", "第三章")] {
            t.entries().create(
                &eid(id),
                Some(&roots.manuscript),
                title,
                Some(&tid(TPL_CHAPTER)),
                false,
            )?;
        }
        t.patch(&patch("patch-a"))?
            .entry(&eid("char-a"))?
            .module(&mid(MOD_KV))?
            .body("人物的一条补丁")?;
        t.patch(&patch("patch-ch"))?
            .entry(&eid("ch-1"))?
            .module(&mid(MOD_KV))?
            .body("章节的一条补丁")?;
        t.create_plot_grid(&eid("ch-1"), &mid(MOD_KV))?;
        t.put_membership(
            &roots.cat_character,
            &eid("char-a"),
            Some(&PosKey::first()),
            Some(Timestamp(10)),
        )?;
        t.put_membership(&eid("missing-host"), &eid("char-a"), None, None)?;
        let kind = RelationTypeId::parse("synthetic-kind").unwrap();
        t.relation_type(&kind)?
            .name("盟友")?
            .direction(RelationDirection::Symmetric)?;
        t.relation_row(&relation("rel-entries"))?
            .relation_type(&kind)?
            .member(RelationSide::Left, &eid("char-a"))?
            .member(RelationSide::Right, &eid("char-b"))?;
        Ok(())
    })
    .0
    .unwrap();
    // A membership whose key names nobody here: its fields do.
    let odd = doc
        .inner
        .core
        .doc
        .get_map(crate::schema::book_v3::MEMBERSHIPS)
        .ensure_mergeable_map("elsewhere|nobody")
        .unwrap();
    odd.insert("member", "char-b").unwrap();
    odd.insert("future", "kept as it is").unwrap();
    doc.inner.core.doc.commit();
    (doc, roots)
}

/// `entry_change_state` as `entry_owned_raw_state` defines the rest of it:
/// the same metadata, records and parent, the entry's own position key in
/// place of the list of its siblings.
fn change_state_from_raw_state(v: &BookViewV3<'_>, e: &Entry) -> serde_json::Value {
    let mut expected = v.entry_owned_raw_state(&e.id).unwrap();
    let map = expected.as_object_mut().unwrap();
    assert!(map.remove("siblings").is_some());
    map.insert("position".into(), serde_json::json!(e.pos));
    expected
}

#[test]
fn entry_change_states_read_every_entry_at_once_as_the_single_read_does() {
    let (doc, _) = book_with_owned_records();
    let v = doc.view();
    let entries = v.entries_raw();
    let all = v.entry_change_states();
    assert_eq!(
        all.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
        entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
        "every entry once, in tree order"
    );
    for ((id, state), e) in all.iter().zip(&entries) {
        assert_eq!(v.entry_change_state(id).as_ref(), Some(state), "{id}");
        assert_eq!(state, &change_state_from_raw_state(&v, e), "{id}");
        assert_eq!(
            state.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["metadata", "parent", "position", "records"],
            "{id}"
        );
        // The owners of a record are those `entry_owned_records` gives it.
        for (collection, rows) in v.entry_owned_records(id) {
            assert_eq!(
                state["records"][collection.root()]
                    .as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>(),
                rows.into_keys().collect::<Vec<_>>(),
                "{id} {}",
                collection.root()
            );
        }
    }
    // The fixture is not vacuous: each kind of record has its owners.
    let keys = |id: &str, root: &str| -> Vec<String> {
        v.entry_change_state(&eid(id)).unwrap()["records"][root]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(keys("char-a", "patches"), ["patch-a"]);
    assert_eq!(keys("ch-1", "patches"), ["patch-ch"]);
    assert_eq!(keys("ch-1", "plot_grids"), [format!("ch-1/{MOD_KV}")]);
    assert_eq!(keys("char-a", "memberships").len(), 2);
    assert_eq!(keys("char-b", "memberships"), ["elsewhere|nobody"]);
    assert_eq!(v.relations().len(), 1);
    assert!(
        !v.entry_owned_records(&eid("char-a"))
            .contains_key(&CollectionV3::Relations)
    );
    assert!(v.entry_change_state(&eid("nobody")).is_none());
}

#[test]
fn an_entry_change_state_follows_the_entry_and_not_its_siblings() {
    let (mut doc, roots) = book_with_owned_records();
    let state = |doc: &BookDocV3, id: &str| doc.view().entry_change_state(&eid(id)).unwrap();
    let siblings = |doc: &BookDocV3, id: &str| {
        doc.view().entry_owned_raw_state(&eid(id)).unwrap()["siblings"].clone()
    };
    let edit = |doc: &mut BookDocV3, f: &dyn Fn(&mut BookTxnV3<'_>) -> Result<()>| {
        let (r, committed) = doc.edit(Origin::User, f);
        r.unwrap();
        assert!(committed.is_some(), "the step wrote something");
    };
    let (one, two, three) = (
        state(&doc, "ch-1"),
        state(&doc, "ch-2"),
        state(&doc, "ch-3"),
    );
    let listed = siblings(&doc, "ch-2");

    // Siblings arrive: one at the end, one in front of them all.
    edit(&mut doc, &|t| {
        t.entries().create(
            &eid("ch-new"),
            Some(&roots.manuscript),
            "新的一章",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        t.entries().create_at(
            &eid("ch-first"),
            Some(&roots.manuscript),
            0,
            "序",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        Ok(())
    });
    assert_ne!(
        siblings(&doc, "ch-2"),
        listed,
        "the sibling list did change"
    );
    for (id, before) in [("ch-1", &one), ("ch-2", &two), ("ch-3", &three)] {
        assert_eq!(&state(&doc, id), before, "{id} after siblings arrived");
    }

    // A sibling moves across the entry: the mover changed, nobody else.
    edit(&mut doc, &|t| {
        t.entries().move_before(&eid("ch-3"), &eid("ch-1"))
    });
    let moved = state(&doc, "ch-3");
    assert_ne!(moved, three);
    assert_eq!(moved["parent"], three["parent"]);
    assert_ne!(moved["position"], three["position"]);
    assert_eq!(moved["metadata"], three["metadata"]);
    assert_eq!(state(&doc, "ch-1"), one);
    assert_eq!(state(&doc, "ch-2"), two);

    // A sibling is trashed, leaves for another parent, and siblings are
    // deleted (one of them keeping a child, which moves up beside the entry).
    edit(&mut doc, &|t| {
        t.entries()
            .entry(&eid("ch-new"))?
            .deleted_at(Some(Timestamp(7)))?;
        Ok(())
    });
    edit(&mut doc, &|t| {
        t.entries().move_to(&eid("ch-3"), Some(&roots.ideas))
    });
    edit(&mut doc, &|t| {
        t.entries().create(
            &eid("under-first"),
            Some(&eid("ch-first")),
            "子条目",
            None,
            false,
        )?;
        Ok(())
    });
    edit(&mut doc, &|t| t.entries().purge_subtree(&eid("ch-new")));
    edit(&mut doc, &|t| {
        t.entries().delete_keep_children(&eid("ch-first"))?;
        Ok(())
    });
    assert_eq!(state(&doc, "ch-1"), one);
    assert_eq!(state(&doc, "ch-2"), two);
    assert_eq!(
        state(&doc, "ch-3")["parent"],
        serde_json::json!(roots.ideas),
        "the entry that left has another home"
    );
    assert_eq!(
        state(&doc, "under-first")["parent"],
        serde_json::json!(roots.manuscript),
        "a child lifted to its grandparent changed its own home"
    );

    // The entry's own moves: among its siblings, then to another parent.
    edit(&mut doc, &|t| {
        t.entries().move_before(&eid("ch-2"), &eid("ch-1"))
    });
    let reordered = state(&doc, "ch-2");
    assert_ne!(reordered["position"], two["position"]);
    assert_eq!(reordered["parent"], two["parent"]);
    assert_eq!(
        state(&doc, "ch-1"),
        one,
        "the entry it passed did not change"
    );
    edit(&mut doc, &|t| {
        t.entries().move_to(&eid("ch-2"), Some(&roots.ideas))
    });
    assert_ne!(state(&doc, "ch-2")["parent"], reordered["parent"]);
    assert_eq!(state(&doc, "ch-1"), one);

    // Its own content still counts, and so do the records it owns.
    edit(&mut doc, &|t| {
        t.entries().entry(&eid("ch-1"))?.title("改了名")?;
        Ok(())
    });
    let renamed = state(&doc, "ch-1");
    assert_ne!(renamed["metadata"], one["metadata"]);
    assert_eq!(renamed["position"], one["position"]);
    edit(&mut doc, &|t| {
        t.patch(&PatchId::parse("patch-ch").unwrap())?
            .body("补丁改了")?;
        Ok(())
    });
    assert_ne!(state(&doc, "ch-1")["records"], renamed["records"]);
}

#[test]
fn an_entry_made_on_two_devices_reads_its_change_state_from_the_kept_node() {
    let (first, roots) = book_with_owned_records();
    let mut one = BookDocV3::load(bid(), 61, &[first.export_snapshot().unwrap()]).unwrap();
    let mut two = BookDocV3::load(bid(), 62, &[first.export_snapshot().unwrap()]).unwrap();
    // Each device makes the entry with the same content before they meet,
    // and gives it a child of its own.
    for (doc, child) in [(&mut one, "child-one"), (&mut two, "child-two")] {
        doc.edit(Origin::User, |t| {
            t.entries()
                .create(
                    &eid("twice"),
                    Some(&roots.ideas),
                    "两台设备各建了一个",
                    Some(&tid(TPL_IDEA_GROUP)),
                    true,
                )?
                .created_at(Some(Timestamp(5)))?;
            t.entries().create(
                &eid(child),
                Some(&eid("twice")),
                child,
                Some(&tid(TPL_IDEA)),
                false,
            )?;
            Ok(())
        })
        .0
        .unwrap();
    }
    let states = |doc: &BookDocV3| -> std::collections::BTreeMap<EntryId, serde_json::Value> {
        doc.view().entry_change_states().into_iter().collect()
    };
    let (before_one, before_two) = (states(&one), states(&two));
    let from_two = two.export_updates_since(&one.version()).unwrap();
    let from_one = one.export_updates_since(&two.version()).unwrap();
    one.import(&from_two, Origin::Sync).unwrap();
    two.import(&from_one, Origin::Sync).unwrap();

    let (after_one, after_two) = (states(&one), states(&two));
    assert_eq!(after_one, after_two, "both devices read the same");
    for doc in [&one, &two] {
        let v = doc.view();
        assert_eq!(
            v.tree_index(crate::schema::book_v3::ENTRIES)["twice"].len(),
            2
        );
        let all = v.entry_change_states();
        assert_eq!(all.len(), v.entries_raw().len(), "the entry is listed once");
        for ((id, state), e) in all.iter().zip(&v.entries_raw()) {
            assert_eq!(v.entry_change_state(id).as_ref(), Some(state), "{id}");
            assert_eq!(state, &change_state_from_raw_state(&v, e), "{id}");
        }
    }
    // The children of both nodes are the entry's children.
    for child in ["child-one", "child-two"] {
        assert_eq!(after_one[&eid(child)]["parent"], "twice");
    }
    // The node kept is the first device's (the smaller tree id). The second
    // node holds the same content at the same key, so on neither device did
    // the entry, its children or anything else change by the meeting.
    for (id, state) in &before_one {
        assert_eq!(&after_one[id], state, "{id} on the first device");
    }
    for (id, state) in &before_two {
        assert_eq!(&after_two[id], state, "{id} on the second device");
    }

    // Moving the entry moves the kept node: that is a change; a move beside
    // it is not.
    one.edit(Origin::User, |t| {
        t.entries().create(
            &eid("beside"),
            Some(&roots.ideas),
            "旁边的",
            Some(&tid(TPL_IDEA)),
            false,
        )?;
        t.entries().move_before(&eid("beside"), &eid("twice"))
    })
    .0
    .unwrap();
    assert_eq!(states(&one)[&eid("twice")], after_one[&eid("twice")]);
    one.edit(Origin::User, |t| {
        t.entries().move_before(&eid("twice"), &eid("beside"))
    })
    .0
    .unwrap();
    assert_ne!(
        states(&one)[&eid("twice")]["position"],
        after_one[&eid("twice")]["position"]
    );
}

#[test]
fn siblings_holding_one_position_key_get_new_keys_when_an_entry_goes_between_them() {
    // The one case in which an entry's position changes without the entry
    // being moved by anyone: two devices each put an entry at the end of the
    // same level, so the two hold the same key; when a third goes between
    // them Loro has no key to give it and re-keys the neighbours.
    let (first, roots) = book_with_owned_records();
    let mut one = BookDocV3::load(bid(), 71, &[first.export_snapshot().unwrap()]).unwrap();
    let mut two = BookDocV3::load(bid(), 72, &[first.export_snapshot().unwrap()]).unwrap();
    for (doc, id) in [(&mut one, "ch-east"), (&mut two, "ch-west")] {
        doc.edit(Origin::User, |t| {
            t.entries().create(
                &eid(id),
                Some(&roots.manuscript),
                id,
                Some(&tid(TPL_CHAPTER)),
                false,
            )?;
            Ok(())
        })
        .0
        .unwrap();
    }
    let from_two = two.export_updates_since(&one.version()).unwrap();
    one.import(&from_two, Origin::Sync).unwrap();
    let state = |doc: &BookDocV3, id: &str| doc.view().entry_change_state(&eid(id)).unwrap();
    let (east, west, third) = (
        state(&one, "ch-east"),
        state(&one, "ch-west"),
        state(&one, "ch-3"),
    );
    assert_eq!(east["position"], west["position"], "one key for both");
    let order = |doc: &BookDocV3| -> Vec<String> {
        doc.view()
            .children_of(Some(&roots.manuscript))
            .into_iter()
            .map(|e| e.id.to_string())
            .collect()
    };
    assert_eq!(order(&one), ["ch-1", "ch-2", "ch-3", "ch-east", "ch-west"]);

    one.edit(Origin::User, |t| {
        t.entries().create_at(
            &eid("ch-between"),
            Some(&roots.manuscript),
            4,
            "夹在中间",
            Some(&tid(TPL_CHAPTER)),
            false,
        )?;
        Ok(())
    })
    .0
    .unwrap();
    assert_eq!(
        order(&one),
        ["ch-1", "ch-2", "ch-3", "ch-east", "ch-between", "ch-west"]
    );
    let (east_after, west_after) = (state(&one, "ch-east"), state(&one, "ch-west"));
    assert_ne!(east_after["position"], west_after["position"]);
    assert!(
        east_after["position"] != east["position"] || west_after["position"] != west["position"],
        "a neighbour was given a new key"
    );
    // Nothing but the key: what they own and where they live is as it was.
    for (before, after) in [(&east, &east_after), (&west, &west_after)] {
        for key in ["metadata", "records", "parent"] {
            assert_eq!(before[key], after[key]);
        }
    }
    // And only the neighbours that shared the key: nobody further away.
    assert_eq!(state(&one, "ch-3"), third);
}

#[test]
fn entry_change_states_leave_out_what_the_tree_readers_leave_out() {
    // The duplicate and cyclic shapes of
    // `structure_snapshot_keeps_duplicate_tree_ids_and_domain_cycle_tolerance`.
    let doc = BookDocV3::create(bid(), 63).unwrap();
    let tree = doc.inner.core.doc.get_tree(crate::schema::book_v3::ENTRIES);
    tree.enable_fractional_index(0);
    let node = |id: &str, parent: Option<loro::TreeID>| {
        let n = tree.create(parent).unwrap();
        let meta = tree.get_meta(n).unwrap();
        meta.insert("id", id).unwrap();
        meta.insert("title", id).unwrap();
        n
    };
    let kept = node("shared", None);
    let copy = node("shared", None);
    // `shared` holds entries: its switch is on (on both copies).
    for n in [kept, copy] {
        tree.get_meta(n).unwrap().insert("level", true).unwrap();
    }
    node("child-one", Some(kept));
    node("child-two", Some(copy));
    let x = node("x", None);
    let y = node("y", None);
    let x_copy = node("x", None);
    let y_copy = node("y", None);
    tree.mov(x, Some(y_copy)).unwrap();
    tree.mov(y, Some(x_copy)).unwrap();
    let v = doc.view();
    let all = v.entry_change_states();
    assert_eq!(
        all.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
        vec![eid("shared"), eid("child-one"), eid("child-two")]
    );
    for ((id, state), e) in all.iter().zip(&v.entries_raw()) {
        assert_eq!(v.entry_change_state(id).as_ref(), Some(state), "{id}");
        assert_eq!(state, &change_state_from_raw_state(&v, e), "{id}");
    }
    assert_eq!(
        all[0].1["position"],
        serde_json::json!(tree.fractional_index(kept).unwrap()),
        "the kept node's key"
    );
    assert_ne!(
        tree.fractional_index(kept),
        tree.fractional_index(copy),
        "the copy sits elsewhere"
    );
    assert_eq!(all[2].1["parent"], "shared");
    assert!(v.entry_change_state(&eid("x")).is_none());
    assert!(v.entry_change_state(&eid("y")).is_none());
}

/// A novel book with entries added by `f`.
fn novel_book(
    peer: u64,
    f: impl FnOnce(&mut BookTxnV3<'_>, &NovelRootEntries) -> Result<()>,
) -> (BookDocV3, NovelRootEntries) {
    let mut doc = BookDocV3::create(bid(), peer).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();
    let (r, _) = doc.edit(Origin::User, |t| f(t, &roots));
    r.unwrap();
    (doc, roots)
}

#[test]
fn the_manuscript_sequence_puts_each_entrys_own_book_prose_before_what_lives_under_it() {
    let chapter = tid(TPL_CHAPTER);
    let group = tid(TPL_GROUP);
    let (doc, roots) = novel_book(70, |t, roots| {
        let ms = Some(&roots.manuscript);
        // A chapter with entries under it: its own prose comes first.
        t.entries()
            .create(&eid("vol"), ms, "第一卷", Some(&chapter), true)?;
        t.entries()
            .create(&eid("ch-a"), Some(&eid("vol")), "甲", Some(&chapter), false)?;
        // A group: its 「说明」 is not part of the book, so it has no number.
        t.entries()
            .create(&eid("grp"), ms, "分组", Some(&group), true)?;
        t.entries()
            .create(&eid("ch-c"), Some(&eid("grp")), "丙", Some(&chapter), false)?;
        t.entries()
            .create(&eid("ch-b"), ms, "乙", Some(&chapter), false)?;
        // A merge left `lifted` under `ch-b`, whose switch is off.
        t.entries().create(
            &eid("lifted"),
            Some(&eid("ch-b")),
            "丁",
            Some(&chapter),
            false,
        )?;
        // Trashed: neither it nor what lives under it counts.
        t.entries()
            .create(&eid("gone"), ms, "删", Some(&chapter), true)?
            .deleted_at(Some(Timestamp(9)))?;
        t.entries().create(
            &eid("gone-child"),
            Some(&eid("gone")),
            "删下",
            Some(&chapter),
            false,
        )?;
        // A chapter under another top-level folder: the book reads from the
        // root, so it is in the book, where that folder is in the tree.
        t.entries()
            .create(&eid("appendix"), None, "附录", Some(&group), true)?;
        t.entries().create(
            &eid("ch-z"),
            Some(&eid("appendix")),
            "戊",
            Some(&chapter),
            false,
        )?;
        Ok(())
    });
    let s = doc.view().structure_snapshot();
    let seq = s.book_sequence();
    let read = |entries: &[FlatEntry<'_>]| -> Vec<(String, u32, Vec<String>)> {
        entries
            .iter()
            .map(|e| {
                (
                    e.entry.title.clone(),
                    e.depth,
                    e.prose.iter().map(|p| p.module.to_string()).collect(),
                )
            })
            .collect()
    };
    let prose = || vec![MOD_PROSE.to_string()];
    // 「甲」 lives under 「第一卷」, which has book prose of its own: it
    // comes right after it. Nothing is numbered.
    assert_eq!(
        read(&seq)[..7],
        vec![
            ("书稿".into(), 0, vec![]),
            ("第一卷".into(), 1, prose()),
            ("甲".into(), 2, prose()),
            ("分组".into(), 1, vec![]),
            ("丙".into(), 2, prose()),
            ("乙".into(), 1, prose()),
            ("丁".into(), 1, prose()),
        ][..]
    );
    // The rest of the tree: the writing template's other roots hold no book
    // prose; the appendix's chapter is in the book where the appendix is.
    assert_eq!(
        s.book_entries()
            .iter()
            .map(|e| e.title.as_str())
            .collect::<Vec<_>>(),
        ["第一卷", "甲", "丙", "乙", "丁", "戊"]
    );
    assert_eq!(seq.last().map(|e| e.entry.id.clone()), Some(eid("ch-z")));
    assert!(
        seq.iter()
            .all(|e| e.entry.id != eid("gone") && e.entry.id != eid("gone-child"))
    );
    assert_eq!(
        s.book_docs().first(),
        Some(&DocId::Body(BodyDocId::new(eid("vol"), mid(MOD_PROSE))))
    );
    // The same walk with every prose: the 「说明」 shows, still not in the book.
    let all = s
        .flatten(
            &roots.manuscript,
            Flatten {
                in_book_only: false,
            },
        )
        .unwrap();
    let description = &all[0].prose;
    assert_eq!(description.len(), 1);
    assert_eq!(description[0].module, mid(MOD_DESCRIPTION));
    assert!(!description[0].in_book);
    assert_eq!(description[0].name, "说明");
}

#[test]
fn entries_under_an_entry_with_book_prose_keep_their_place_and_words() {
    let chapter = tid(TPL_CHAPTER);
    let group = tid(TPL_GROUP);
    let (doc, roots) = novel_book(72, |t, roots| {
        let ms = Some(&roots.manuscript);
        // 第一章 with its switch on and three entries with book prose under
        // it, one of them a level with an entry of its own, and a group
        // (no book prose) with a chapter under it.
        t.entries()
            .create(&eid("one"), ms, "第一章", Some(&chapter), true)?;
        for (id, title) in [("s1", "一"), ("s2", "二"), ("s3", "三")] {
            t.entries().create(
                &eid(id),
                Some(&eid("one")),
                title,
                Some(&chapter),
                id == "s2",
            )?;
        }
        t.entries().create(
            &eid("deep"),
            Some(&eid("s2")),
            "二之一",
            Some(&chapter),
            false,
        )?;
        t.entries()
            .create(&eid("inner"), Some(&eid("one")), "小组", Some(&group), true)?;
        t.entries().create(
            &eid("inner-ch"),
            Some(&eid("inner")),
            "四",
            Some(&chapter),
            false,
        )?;
        t.entries()
            .create(&eid("two"), ms, "第二章", Some(&chapter), false)?;
        // 第一卷 has no book prose.
        t.entries()
            .create(&eid("vol"), ms, "第一卷", Some(&group), true)?;
        t.entries().create(
            &eid("three"),
            Some(&eid("vol")),
            "第三章",
            Some(&chapter),
            false,
        )?;
        t.entries().create(
            &eid("four"),
            Some(&eid("vol")),
            "第四章",
            Some(&chapter),
            false,
        )?;
        t.entries()
            .create(&eid("five"), ms, "第五章", Some(&chapter), false)?;
        // A top-level entry whose own level has book prose (a preface) and
        // chapters under it: in the book where it is in the tree.
        t.entries()
            .create(&eid("extra"), None, "番外", Some(&chapter), true)?;
        t.entries().create(
            &eid("extra-1"),
            Some(&eid("extra")),
            "番外一",
            Some(&chapter),
            false,
        )?;
        t.entries().create(
            &eid("extra-2"),
            Some(&eid("extra")),
            "番外二",
            Some(&chapter),
            false,
        )?;
        Ok(())
    });
    let s = doc.view().structure_snapshot();
    let seq = s.book_sequence();
    let read: Vec<(&str, u32, usize)> = seq
        .iter()
        .take(13)
        .map(|e| (e.entry.id.as_str(), e.depth, e.prose.len()))
        .collect();
    assert_eq!(
        read,
        vec![
            (roots.manuscript.as_str(), 0, 0),
            ("one", 1, 1),
            ("s1", 2, 1),
            ("s2", 2, 1),
            ("deep", 3, 1),
            ("s3", 2, 1),
            ("inner", 2, 0),
            ("inner-ch", 3, 1),
            ("two", 1, 1),
            ("vol", 1, 0),
            ("three", 2, 1),
            ("four", 2, 1),
            ("five", 1, 1),
        ]
    );
    // The sequence, its documents (export, the word count) and the entries
    // that carry book prose, in reading order; nothing is numbered.
    let body = |id: &str| DocId::Body(BodyDocId::new(eid(id), mid(MOD_PROSE)));
    let with_prose = [
        "one", "s1", "s2", "deep", "s3", "inner-ch", "two", "three", "four", "five", "extra",
        "extra-1", "extra-2",
    ];
    assert_eq!(
        s.book_docs(),
        with_prose.iter().map(|id| body(id)).collect::<Vec<_>>()
    );
    assert_eq!(
        s.book_entries()
            .iter()
            .map(|e| e.id.as_str().to_owned())
            .collect::<Vec<_>>(),
        with_prose.map(str::to_owned)
    );

    // A whole-book view from `extra` (`FlattenFrom::Entry`): its preface,
    // then the chapters under it.
    let extra: Vec<(&str, u32)> = s
        .sequence(
            &FlattenFrom::Entry {
                entry: eid("extra"),
            },
            true,
        )
        .unwrap()
        .into_iter()
        .map(|e| (e.entry.id.as_str(), e.depth))
        .collect();
    assert_eq!(extra, vec![("extra", 0), ("extra-1", 1), ("extra-2", 1)]);
}

#[test]
fn flattening_a_lane_reads_its_members_in_lane_order_once_and_leaves_the_manuscript_alone() {
    let chapter = tid(TPL_CHAPTER);
    let (doc, _) = novel_book(71, |t, roots| {
        // `holder` lives at the root and accepts; the storyline lives under it
        // and has `holder` as a member: a cycle through a membership.
        t.entries()
            .create(&eid("holder"), None, "容器", Some(&tid(TPL_GROUP)), true)?
            .overrides(Some(&LevelSettingsOverride {
                accept: Some(true),
                ..LevelSettingsOverride::default()
            }))?;
        t.entries().create(
            &eid("sl"),
            Some(&eid("holder")),
            "主线",
            Some(&tid(TPL_STORYLINE)),
            true,
        )?;
        t.entries().create(
            &eid("own"),
            Some(&eid("sl")),
            "线上的构想",
            Some(&tid(TPL_IDEA)),
            false,
        )?;
        for (id, title) in [("ch-a", "甲"), ("ch-b", "乙"), ("ch-t", "删")] {
            t.entries().create(
                &eid(id),
                Some(&roots.manuscript),
                title,
                Some(&chapter),
                false,
            )?;
        }
        t.entries()
            .entry(&eid("ch-t"))?
            .deleted_at(Some(Timestamp(3)))?;
        let p = |s: &str| PosKey::parse(s).unwrap();
        // The lane's own order (not in any view): `ch-b` after `ch-a` although created later.
        t.put_membership(&eid("sl"), &eid("ch-b"), Some(&p("a1")), None)?;
        t.put_membership(&eid("sl"), &eid("ch-a"), Some(&p("a0")), None)?;
        t.put_membership(&eid("sl"), &eid("holder"), Some(&p("a2")), None)?;
        t.put_membership(&eid("sl"), &eid("ch-t"), Some(&p("a3")), None)?;
        // `ch-a` belongs to `holder` too: still once.
        t.put_membership(&eid("holder"), &eid("ch-a"), None, None)?;
        Ok(())
    });
    let s = doc.view().structure_snapshot();
    let titles = |from: &str| -> Vec<(String, u32)> {
        s.flatten(&eid(from), Flatten { in_book_only: true })
            .unwrap()
            .into_iter()
            .map(|e| (e.entry.title.clone(), e.depth))
            .collect()
    };
    // Residents first, then members; each entry once; the trashed member not at all.
    assert_eq!(
        titles("sl"),
        vec![
            ("主线".into(), 0),
            ("线上的构想".into(), 1),
            ("甲".into(), 1),
            ("乙".into(), 1),
            ("容器".into(), 1),
        ]
    );
    assert_eq!(
        titles("holder"),
        vec![
            ("容器".into(), 0),
            ("主线".into(), 1),
            ("线上的构想".into(), 2),
            ("甲".into(), 2),
            ("乙".into(), 2),
        ]
    );
    // The book reads from the root with the same walk: 书稿's chapters
    // first, each entry once (甲 and 乙 are not read again under 主线); the
    // idea's prose is not book prose.
    let book: Vec<String> = s
        .book_sequence()
        .into_iter()
        .map(|e| e.entry.title.clone())
        .collect();
    assert_eq!(book[..3], ["书稿", "甲", "乙"]);
    assert_eq!(book[book.len() - 3..], ["容器", "主线", "线上的构想"]);
    assert_eq!(book.iter().filter(|t| *t == "甲").count(), 1);
    assert_eq!(
        s.book_entries()
            .iter()
            .map(|e| e.title.as_str())
            .collect::<Vec<_>>(),
        ["甲", "乙"]
    );
    // Only a live entry whose switch is on can be a starting point.
    assert_eq!(
        s.flatten(&eid("ch-a"), Flatten::default()).unwrap_err(),
        NotALevel(eid("ch-a"))
    );
}

#[test]
fn switching_off_trashes_live_descendants_in_place_and_keeps_already_trashed_entries() {
    let chapter = tid(TPL_CHAPTER);
    let (mut doc, roots) = novel_book(72, |t, roots| {
        t.entries().create(
            &eid("vol"),
            Some(&roots.manuscript),
            "卷",
            Some(&tid(TPL_GROUP)),
            true,
        )?;
        t.entries()
            .entry(&eid("vol"))?
            .overrides(Some(&LevelSettingsOverride {
                auto_link: Some(true),
                ..LevelSettingsOverride::default()
            }))?;
        for id in ["c1", "c2", "c3"] {
            t.entries()
                .create(&eid(id), Some(&eid("vol")), id, Some(&chapter), id == "c3")?;
        }
        t.entries()
            .entry(&eid("c2"))?
            .deleted_at(Some(Timestamp(4)))?;
        t.entries()
            .create(&eid("c3a"), Some(&eid("c3")), "c3a", Some(&chapter), false)?;
        Ok(())
    });
    let (trashed, _) = doc.edit(Origin::User, |t| {
        t.entries().switch_level_off(&eid("vol"), Timestamp(10))
    });
    assert_eq!(trashed.unwrap(), vec![eid("c1"), eid("c3"), eid("c3a")]);
    let v = doc.view();
    let raw = v.entries_raw();
    let at = |id: &str| raw.iter().find(|e| e.id == eid(id)).unwrap();
    // Descendants stay in place in the LoroTree; live ones get Timestamp(10),
    // already-trashed `c2` keeps Timestamp(4).
    assert_eq!(at("c1").parent, Some(eid("vol")));
    assert_eq!(at("c2").parent, Some(eid("vol")));
    assert_eq!(at("c3").parent, Some(eid("vol")));
    assert_eq!(at("c3a").parent, Some(eid("c3")));
    assert_eq!(at("c1").deleted_at, Some(Timestamp(10)));
    assert_eq!(at("c2").deleted_at, Some(Timestamp(4)));
    assert_eq!(at("c3").deleted_at, Some(Timestamp(10)));
    assert_eq!(at("c3a").deleted_at, Some(Timestamp(10)));
    // `vol` keeps its place and its overrides; only its switch changed.
    assert_eq!(at("vol").parent, Some(roots.manuscript.clone()));
    assert!(!at("vol").level);
    assert!(
        at("vol")
            .overrides
            .as_ref()
            .is_some_and(|o| o.auto_link == Some(true))
    );
    assert!(v.children_of(Some(&eid("vol"))).is_empty());
}

#[test]
fn entry_headers_read_what_the_checks_read_like_a_full_read() {
    let (doc, _) = novel_book(73, |t, roots| {
        let fmod = mid(MOD_FIELDS);
        for (id, title, alias) in [("p1", "林凯", "凯哥"), ("p2", "凯哥", "阿凯")] {
            t.entries()
                .create(
                    &eid(id),
                    Some(&roots.cat_character),
                    title,
                    Some(&tid(TPL_CHARACTER)),
                    false,
                )?
                .created_at(Some(Timestamp(if id == "p1" { 1 } else { 2 })))?
                .auto_link(true)?
                .set_field(
                    &fmod,
                    "aliases",
                    Some(&FieldValue::List(vec![alias.into()])),
                )?
                .set_field(&fmod, "summary", Some(&FieldValue::Text("长摘要".into())))?;
        }
        t.entries()
            .entry(&eid("p2"))?
            .deleted_at(Some(Timestamp(3)))?;
        Ok(())
    });
    let v = doc.view();
    let templates = v.templates_map();
    let full = v.entries_map();
    let headers = v.entry_headers();
    assert_eq!(full.len(), headers.len());
    for (id, e) in &full {
        let h = &headers[id];
        assert_eq!(
            (
                &h.parent,
                &h.title,
                &h.template,
                h.level,
                h.auto_link,
                &h.overrides
            ),
            (
                &e.parent,
                &e.title,
                &e.template,
                e.level,
                e.auto_link,
                &e.overrides
            ),
            "{id}"
        );
        assert_eq!((h.created_at, h.deleted_at), (e.created_at, e.deleted_at));
        assert_eq!(h.aliases(&templates), e.aliases(&templates), "{id}");
    }
    // Only alias fields are read.
    assert!(!headers[&eid("p1")].fields[&mid(MOD_FIELDS)].contains_key("summary"));
    assert_eq!(
        AutolinkNames::of(&headers, &templates),
        AutolinkNames::of(&full, &templates)
    );
    // One entry with its conflict, as the full read marks it.
    let (doc, _) = novel_book(74, |t, roots| {
        for (id, title) in [("q1", "同名"), ("q2", "同名")] {
            t.entries()
                .create(
                    &eid(id),
                    Some(&roots.cat_character),
                    title,
                    Some(&tid(TPL_CHARACTER)),
                    false,
                )?
                .created_at(Some(Timestamp(if id == "q1" { 1 } else { 2 })))?
                .auto_link(true)?;
        }
        Ok(())
    });
    let v = doc.view();
    for e in v.entries() {
        assert_eq!(v.entry(&e.id).unwrap(), e, "{}", e.id);
    }
    assert_eq!(v.entry(&eid("q2")).unwrap().name_conflict, Some(eid("q1")));
}

#[test]
fn project_book_reads_from_the_root_and_never_an_old_start() {
    let chapter = tid(TPL_CHAPTER);
    let p = |s: &str| PosKey::parse(s).unwrap();
    let (mut doc, roots) = novel_book(75, |t, roots| {
        // Put `故事线` ahead of `书稿` at the top level so the book (read
        // from the root) visits storylines first and picks up unlinked
        // chapters under `书稿` afterwards.
        t.entries()
            .move_before(&roots.storylines, &roots.manuscript)?;
        t.entries().create(
            &eid("sl-top"),
            Some(&roots.storylines),
            "上线",
            Some(&tid(TPL_STORYLINE)),
            false,
        )?;
        t.entries().create(
            &eid("sl-bot"),
            Some(&roots.storylines),
            "下线",
            Some(&tid(TPL_STORYLINE)),
            false,
        )?;
        for (id, title) in [
            ("ch-1", "章一"),
            ("ch-2", "章二"),
            ("ch-3", "章三"),
            ("ch-free", "游离章"),
        ] {
            t.entries().create(
                &eid(id),
                Some(&roots.manuscript),
                title,
                Some(&chapter),
                false,
            )?;
        }
        // Memberships: `sl-top` holds ch-2 then ch-1; `sl-bot` holds ch-3 and ch-1.
        t.put_membership(&eid("sl-top"), &eid("ch-2"), Some(&p("a0")), None)?;
        t.put_membership(&eid("sl-top"), &eid("ch-1"), Some(&p("a1")), None)?;
        t.put_membership(&eid("sl-bot"), &eid("ch-3"), Some(&p("a0")), None)?;
        t.put_membership(&eid("sl-bot"), &eid("ch-1"), Some(&p("a1")), None)?;

        let tv = t.timeline_view(&roots.narrative_view)?;
        // Its lanes are what lives in 故事线, in order: sl-top, sl-bot.
        tv
            // Scale: ch-3 and ch-2 tie at 10.0 (`sl-top` is above `sl-bot`, so ch-2 wins);
            // ch-1 is unplaced and sorts last!
            .put_placement(&eid("ch-3"), 10.0, None)?
            .put_placement(&eid("ch-2"), 10.0, None)?;
        Ok(())
    });

    let book_titles = |doc: &BookDocV3| -> Vec<String> {
        doc.view()
            .structure_snapshot()
            .book_entries()
            .into_iter()
            .map(|e| e.title)
            .collect()
    };
    let flattened = |doc: &BookDocV3, from: &FlattenFrom| -> Option<Vec<String>> {
        doc.view()
            .structure_snapshot()
            .sequence(from, true)
            .ok()
            .map(|seq| {
                seq.into_iter()
                    .filter(|e| !e.prose.is_empty())
                    .map(|e| e.entry.title.clone())
                    .collect()
            })
    };

    // 1. From the root: `故事线` precedes `书稿`, so chapters in storylines
    //    come first (along the view's scale, the lanes being in it) and
    //    `游离章` comes after, each once.
    let from_root = vec!["章二", "章一", "章三", "游离章"];
    assert_eq!(book_titles(&doc), from_root);

    // 2. A start an older book stored is not read, and is no part of the
    //    definition read back.
    doc.edit(Origin::User, |t| {
        let project = t.view().doc.get_map(crate::schema::book_v3::PROJECT);
        let Some(loro::ValueOrContainer::Container(loro::Container::Map(book))) =
            project.get("book")
        else {
            panic!("the writing project has a book");
        };
        let mut start = std::collections::HashMap::<String, loro::LoroValue>::new();
        start.insert("kind".into(), "lane".into());
        start.insert("view".into(), roots.narrative_view.as_str().into());
        start.insert("entry".into(), "sl-bot".into());
        book.insert("root", start)?;
        t.project().book_word_target(Some(50_000))?;
        Ok(())
    })
    .0
    .unwrap();
    assert_eq!(book_titles(&doc), from_root);
    assert_eq!(
        doc.view().project().book,
        Some(ProjectBook {
            word_target_set: Some(50_000),
            daily_word_target_set: None,
        })
    );

    // 3. A whole-book view from the view reads along its scale across lanes
    //    (`ch-2` before `ch-3` by top-to-bottom lane, unplaced `ch-1` last,
    //    `ch-free` in no lane of the view); from one lane, only its entries.
    let view = FlattenFrom::View {
        view: roots.narrative_view.clone(),
    };
    let lane = FlattenFrom::Lane {
        view: roots.narrative_view.clone(),
        entry: eid("sl-bot"),
    };
    assert_eq!(
        flattened(&doc, &view).unwrap(),
        vec!["章二", "章三", "章一"]
    );
    assert_eq!(flattened(&doc, &lane).unwrap(), vec!["章三", "章一"]);

    // 4. A lane that went to Recently Deleted is no place to start from; the
    //    book is not touched by it.
    let at_before_trash = doc.frontiers();
    doc.edit(Origin::User, |t| {
        t.entries()
            .entry(&eid("sl-bot"))?
            .deleted_at(Some(Timestamp(99)))?;
        Ok(())
    })
    .0
    .unwrap();
    assert_eq!(flattened(&doc, &lane), None);
    assert_eq!(book_titles(&doc), from_root, "章三 lives in 书稿");

    // 5. Turning `project.book` off (`None`) yields an empty sequence, and
    //    `restore_map_snapshot(CollectionV3::Project, "book", ...)` restores
    //    the previous book.
    let snap = doc.export_snapshot().unwrap();
    let reader_before = BookReaderV3::load_at(bid(), &[snap], &at_before_trash).unwrap();
    let saved_book = reader_before
        .view()
        .map_snapshot(CollectionV3::Project, "book");
    doc.edit(Origin::User, |t| {
        t.project().book(None)?;
        Ok(())
    })
    .0
    .unwrap();
    assert!(doc.view().project().book.is_none());
    assert!(book_titles(&doc).is_empty());
    doc.edit(Origin::User, |t| {
        t.restore_map_snapshot(CollectionV3::Project, "book", saved_book.as_ref())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view().project().book.unwrap().word_target_set,
        Some(50_000)
    );
}

#[test]
fn lane_members_order_follows_reference_view_scale_and_places_unpositioned_last() {
    let pk = |s: &str| PosKey::parse(s).unwrap();
    let v_first = TimelineViewId::parse("view-first").unwrap();
    let v_second = TimelineViewId::parse("view-second").unwrap();
    let (mut doc, roots) = novel_book(76, |t, roots| {
        t.entries().create(
            &eid("lane"),
            Some(&roots.storylines),
            "支线",
            Some(&tid(crate::v3::novel::TPL_STORYLINE)),
            false,
        )?;
        for (id, title) in [("c1", "章一"), ("c2", "章二"), ("c3", "章三")] {
            t.entries().create(
                &eid(id),
                Some(&roots.manuscript),
                title,
                Some(&tid(crate::v3::novel::TPL_CHAPTER)),
                false,
            )?;
        }
        // Plain host (not in any view): ordered by `(membership.pos, id)`.
        t.put_membership(&roots.cat_character, &eid("c1"), Some(&pk("a9")), None)?;
        t.put_membership(&roots.cat_character, &eid("c2"), Some(&pk("a0")), None)?;

        // Swimlane with deliberately conflicting stored `membership.pos`:
        // once `lane` is in a view, `membership.pos` must be ignored.
        t.put_membership(&eid("lane"), &eid("c1"), Some(&pk("a9")), None)?;
        t.put_membership(&eid("lane"), &eid("c2"), Some(&pk("a2")), None)?;
        t.put_membership(&eid("lane"), &eid("c3"), Some(&pk("a0")), None)?;

        // Both views bind 故事线, where `lane` lives; the narrative view
        // binds nothing here, so only these two have `lane` as a lane.
        t.timeline_view(&roots.narrative_view)?.level(None)?;
        let w1 = t.timeline_view(&v_first)?;
        w1.name("视图一")?
            .pos(Some(&pk("a0")))?
            .level(Some(&roots.storylines))?
            .put_placement(&eid("c1"), 1.0, None)?
            .put_placement(&eid("c2"), 5.0, None)?;
        // `c3` intentionally unplaced in `view-first` (e.g. from concurrent merge):
        // must appear at the end on read (`VIEW-LANE-MEMBERS-PLACED`).

        let w2 = t.timeline_view(&v_second)?;
        w2.name("视图二")?
            .pos(Some(&pk("a1")))?
            .level(Some(&roots.storylines))?
            .put_placement(&eid("c2"), -2.0, None)?
            .put_placement(&eid("c3"), 0.0, None)?
            .put_placement(&eid("c1"), 9.0, None)?;
        Ok(())
    });

    // 1. Plain host uses `(membership.pos, id)`; swimlane uses the first view
    //    it is in, `view-first`.
    let snap = doc.view().structure_snapshot();
    assert!(snap.lane_reference_view(&roots.cat_character).is_none());
    assert_eq!(
        snap.lane_members_order(&roots.cat_character)
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        vec!["c2", "c1"]
    );
    assert_eq!(
        snap.lane_reference_view(&eid("lane"))
            .map(|v| v.id.as_str()),
        Some("view-first")
    );
    assert_eq!(
        snap.lane_members_order(&eid("lane"))
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        vec!["c1", "c2", "c3"]
    );
    assert_eq!(
        snap.members_of(&eid("lane")),
        snap.lane_members_order(&eid("lane"))
    );
    // Walking down from `storylines` folder reads `lane`'s members in `lane_members_order`.
    let walked: Vec<String> = snap
        .sequence(
            &FlattenFrom::Entry {
                entry: roots.storylines.clone(),
            },
            true,
        )
        .unwrap()
        .into_iter()
        .filter(|f| !f.prose.is_empty())
        .map(|f| f.entry.id.to_string())
        .collect();
    assert_eq!(walked, vec!["c1", "c2", "c3"]);

    // 2. Putting `view-second` before `view-first` makes it the first view
    //    `lane` is in: the reference view for its own page and folder walks
    //    (the book has no start to prefer one).
    doc.edit(Origin::User, |t| {
        let before = PosKey::between(None, Some(&pk("a0"))).unwrap();
        t.timeline_view(&v_second)?.pos(Some(&before))?;
        Ok(())
    })
    .0
    .unwrap();
    let snap = doc.view().structure_snapshot();
    assert_eq!(
        snap.lane_reference_view(&eid("lane"))
            .map(|v| v.id.as_str()),
        Some("view-second")
    );
    assert_eq!(
        snap.lane_members_order(&eid("lane"))
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        vec!["c2", "c3", "c1"]
    );
    let walked: Vec<String> = snap
        .sequence(
            &FlattenFrom::Entry {
                entry: roots.storylines,
            },
            true,
        )
        .unwrap()
        .into_iter()
        .filter(|f| !f.prose.is_empty())
        .map(|f| f.entry.id.to_string())
        .collect();
    assert_eq!(walked, vec!["c2", "c3", "c1"]);
}

#[test]
fn media_items_assets_and_media_comment_parts_round_trip() {
    use dr_model::kind::{AssetKind, CommentOrigin};
    use dr_model::shared::{Asset, MaterialRegion};

    let img_id = AssetId::parse("as-img").unwrap();
    let img = Asset {
        id: img_id.clone(),
        kind: AssetKind::Image,
        name: "地图.png".into(),
        mime: "image/png".into(),
        size: 42,
        sha256: "a".repeat(64),
        width: Some(800),
        height: Some(600),
        created_at: Some(Timestamp(1234)),
        folder: Some(AssetFolderId::parse("af-maps").unwrap()),
        pos: Some(PosKey::first()),
        deleted_at: None,
        trashed_with: None,
    };
    let item_1 = MediaItemId::parse("mi-1").unwrap();
    let item_2 = MediaItemId::parse("mi-2").unwrap();
    let cid = CommentId::parse("c-media").unwrap();
    let asset_cid = CommentId::parse("c-asset-region").unwrap();

    let (mut doc, _roots) = novel_book(77, |t, roots| {
        t.asset_folder(&AssetFolderId::parse("af-maps").unwrap())?
            .name("地图")?;
        t.put_asset(&img)?;
        t.template(&tid("tpl-custom-media"))?
            .set_full(&EntryTemplate {
                id: tid("tpl-custom-media"),
                name: "图集".into(),
                mark: None,
                color: None,
                agent: None,
                modules: vec![ModuleSpec {
                    id: mid(MOD_MEDIA),
                    kind: ModuleKind::Media,
                    name: "文件".into(),
                    pos: Some(PosKey::first()),
                    config: ModuleConfig::default(),
                    agent: None,
                }],
                level: false,
                linkable: true,
                settings: LevelSettingsOverride::default(),
                verbs: Vec::new(),
                deleted_at: None,
            })?;
        let w = t.entries().create(
            &eid("m-map"),
            Some(&roots.ideas),
            "古地图",
            Some(&tid("tpl-custom-media")),
            false,
        )?;
        w.put_media(
            &mid(MOD_MEDIA),
            &MediaItem {
                id: item_1.clone(),
                asset: img_id.clone(),
                caption: "全貌".into(),
                pos: Some(PosKey::parse("a1").unwrap()),
            },
        )?
        .put_media(
            &mid(MOD_MEDIA),
            &MediaItem {
                id: item_2.clone(),
                asset: AssetId::parse("as-missing").unwrap(),
                caption: "局部".into(),
                pos: Some(PosKey::parse("a0").unwrap()),
            },
        )?;
        let c = t.comment(&cid)?;
        c.origin(&CommentOrigin::Manual)?
            .target(Some(&EntityRef::new(EntityKind::Entry, "m-map")))?
            .module(Some(&mid(MOD_MEDIA)))?
            .part(Some(&CommentPart::Media {
                asset: img_id.clone(),
                region: Some(MaterialRegion::new(None, 0.1, 0.2, 0.3, 0.4).unwrap()),
            }))?
            .body("城门位置")?;
        let ac = t.comment(&asset_cid)?;
        ac.origin(&CommentOrigin::Manual)?
            .target(Some(&EntityRef::new(EntityKind::Asset, img_id.as_str())))?
            .part(Some(&CommentPart::Region {
                region: MaterialRegion::new(None, 0.2, 0.3, 0.4, 0.5).unwrap(),
            }))?
            .body("北门水闸")?;
        Ok(())
    });

    // Asset immutability: same_file succeeds, altered size fails with Locked.
    let mut bad = img.clone();
    bad.size = 99;
    assert!(matches!(
        doc.edit(Origin::User, |t| t.put_asset(&bad)).0,
        Err(crate::error::DocError::Locked(_))
    ));
    assert_eq!(doc.view().assets()[0].name, "地图.png");
    assert_eq!(doc.view().assets()[0].created_at, Some(Timestamp(1234)));
    assert_eq!(
        doc.view().assets()[0].folder.as_ref().map(|f| f.as_str()),
        Some("af-maps")
    );
    assert_eq!(doc.view().assets()[0].pos, Some(PosKey::first()));
    assert!(!doc.view().comment(&asset_cid).unwrap().target_missing);

    // Media items sort by (pos, id), keep unregistered asset ids on read without dropping rows,
    // and CommentPart::Media locates item_1 cleanly.
    let e = doc.view().entry(&eid("m-map")).unwrap();
    let tpls = doc.view().templates_map();
    let vis = e.visible_media(&tpls);
    assert_eq!(vis.len(), 1);
    assert_eq!(
        vis[&mid(MOD_MEDIA)]
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["mi-2", "mi-1"]
    );
    assert!(!doc.view().comment(&cid).unwrap().target_missing);

    // Trashing the asset hides it from assets() and marks its direct comment target_missing,
    // while restoring it brings both back.
    doc.edit(Origin::User, |t| {
        t.asset(&img_id)?
            .deleted_at(Some(Timestamp(2000)))
            .map(|_| ())
    })
    .0
    .unwrap();
    assert!(doc.view().assets().is_empty());
    assert_eq!(doc.view().assets_raw().len(), 1);
    assert!(doc.view().comment(&asset_cid).unwrap().target_missing);
    doc.edit(Origin::User, |t| {
        t.asset(&img_id)?.deleted_at(None).map(|_| ())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().assets().len(), 1);
    assert!(!doc.view().comment(&asset_cid).unwrap().target_missing);

    // Snapshot before removal, remove item_1 -> comment degrades to target_missing,
    // then restore_entry brings item_1 back!
    let f_before = doc.frontiers();
    let snap_bytes = doc.export_snapshot().unwrap();
    doc.edit(Origin::User, |t| {
        t.entries()
            .entry(&eid("m-map"))?
            .remove_media(&mid(MOD_MEDIA), &item_1)
            .map(|_| ())
    })
    .0
    .unwrap();
    assert!(doc.view().comment(&cid).unwrap().target_missing);

    let reader_before = BookReaderV3::load_at(bid(), &[snap_bytes], &f_before).unwrap();
    let saved = reader_before.view().entry_snapshot(&eid("m-map")).unwrap();
    doc.edit(Origin::User, |t| t.restore_entry(&eid("m-map"), &saved))
        .0
        .unwrap();
    assert_eq!(
        doc.view().entry(&eid("m-map")).unwrap().media[&mid(MOD_MEDIA)].len(),
        2
    );
    assert!(!doc.view().comment(&cid).unwrap().target_missing);
}

/// A folder purged on one device while another moved a file or a folder
/// into it leaves ids that name no folder. They read as the top of the
/// library, so nothing is out of sight (and nothing reads as trashed).
#[test]
fn a_file_or_folder_whose_folder_is_gone_reads_at_the_top_of_the_library() {
    use dr_model::kind::AssetKind;
    use dr_model::shared::Asset;

    let gone = AssetFolderId::parse("af-gone").unwrap();
    let kept = AssetFolderId::parse("af-kept").unwrap();
    let file = AssetId::parse("as-stray").unwrap();
    let (mut doc, _roots) = novel_book(78, |t, _| {
        t.asset_folder(&gone)?.name("旧图")?;
        t.asset_folder(&kept)?.name("草图")?.parent(Some(&gone))?;
        t.put_asset(&Asset {
            id: file.clone(),
            kind: AssetKind::Image,
            name: "灯塔.png".into(),
            mime: "image/png".into(),
            size: 7,
            sha256: "b".repeat(64),
            width: Some(2),
            height: Some(2),
            created_at: Some(Timestamp(1)),
            folder: Some(gone.clone()),
            pos: Some(PosKey::first()),
            deleted_at: None,
            trashed_with: None,
        })
    });
    assert_eq!(doc.view().asset(&file).unwrap().folder, Some(gone.clone()));
    assert_eq!(
        doc.view().asset_folder_raw(&kept).unwrap().parent,
        Some(gone.clone())
    );

    // What the merge leaves: the folder's record is gone, the two ids stay.
    doc.edit(Origin::User, |t| {
        t.purge(CollectionV3::AssetFolders, gone.as_str())
    })
    .0
    .unwrap();
    let v = doc.view();
    assert_eq!(v.asset(&file).unwrap().folder, None);
    assert_eq!(v.asset_raw(&file).unwrap().folder, None);
    assert_eq!(v.assets().len(), 1);
    assert_eq!(v.assets()[0].folder, None);
    assert_eq!(v.assets_raw()[0].folder, None);
    assert_eq!(v.asset_folder_raw(&kept).unwrap().parent, None);
    for folders in [v.asset_folders(), v.asset_folders_raw()] {
        assert_eq!(folders.len(), 1);
        assert_eq!(
            (folders[0].id.as_str(), &folders[0].parent),
            ("af-kept", &None)
        );
    }
}

/// DY fix 5: the whole-book read marks a comment on a prose embed as not
/// located once its prose no longer holds the embed (asked through
/// `comments_with_embeds`; prose it does not know leaves the comment as is).
#[test]
fn comments_on_a_gone_embed_read_as_not_located_on_the_book_side() {
    let chapter = tid(TPL_CHAPTER);
    let cid = CommentId::parse("c-embed").unwrap();
    let embed = EmbedId::parse("emb-1").unwrap();
    let (doc, _) = novel_book(78, |t, roots| {
        t.entries().create(
            &eid("ch"),
            Some(&roots.manuscript),
            "一",
            Some(&chapter),
            false,
        )?;
        t.comment(&cid)?
            .origin(&CommentOrigin::Manual)?
            .target(Some(&EntityRef::new(EntityKind::Entry, "ch")))?
            .module(Some(&mid(MOD_PROSE)))?
            .part(Some(&CommentPart::Embed {
                embed: embed.clone(),
                region: None,
            }))?
            .body("图")?;
        Ok(())
    });
    let mut asked = Vec::new();
    let read = |present: Option<HashSet<EmbedId>>, asked: &mut Vec<(EntryId, ModuleId)>| {
        doc.view()
            .comments_with_embeds(None, &mut |e, m| {
                asked.push((e.clone(), m.clone()));
                present.clone()
            })
            .into_iter()
            .find(|c| c.id == cid)
            .unwrap()
            .target_missing
    };
    assert!(!read(Some(HashSet::from([embed.clone()])), &mut asked));
    assert!(read(Some(HashSet::new()), &mut asked));
    assert!(!read(None, &mut asked), "unknown prose leaves it located");
    assert_eq!(asked, vec![(eid("ch"), mid(MOD_PROSE)); 3]);
    // The plain read cannot see inside prose and keeps it located.
    assert!(!doc.view().comment(&cid).unwrap().target_missing);
}

/// DY fix 6: a comment on a whole module reads as not located once the
/// module is gone (the entry's template changed, the module was removed);
/// switching back brings it back.
#[test]
fn a_whole_module_comment_is_not_located_once_its_module_is_gone() {
    let cid = CommentId::parse("c-module").unwrap();
    let whole = CommentId::parse("c-entry").unwrap();
    let (mut doc, roots) = novel_book(79, |t, roots| {
        t.entries().create(
            &eid("idea"),
            Some(&roots.ideas),
            "念",
            Some(&tid(TPL_NOTE)),
            false,
        )?;
        t.comment(&cid)?
            .origin(&CommentOrigin::Manual)?
            .target(Some(&EntityRef::new(EntityKind::Entry, "idea")))?
            .module(Some(&mid(MOD_PROSE)))?
            .body("整篇")?;
        t.comment(&whole)?
            .origin(&CommentOrigin::Manual)?
            .target(Some(&EntityRef::new(EntityKind::Entry, "idea")))?
            .body("整个条目")?;
        Ok(())
    });
    let _ = roots;
    let missing = |doc: &BookDocV3, id: &CommentId| {
        (
            doc.view().comment(id).unwrap().target_missing,
            doc.view()
                .comments()
                .into_iter()
                .find(|c| &c.id == id)
                .unwrap()
                .target_missing,
        )
    };
    assert_eq!(missing(&doc, &cid), (false, false));
    // A template without that module: the comment has no place.
    doc.edit(Origin::User, |t| {
        t.template(&tid("tpl-bare"))?.set_full(&EntryTemplate {
            id: tid("tpl-bare"),
            name: "空".into(),
            mark: None,
            color: None,
            agent: None,
            modules: Vec::new(),
            level: false,
            linkable: true,
            settings: LevelSettingsOverride::default(),
            verbs: Vec::new(),
            deleted_at: None,
        })?;
        t.entries()
            .entry(&eid("idea"))?
            .template(Some(&tid("tpl-bare")))
            .map(|_| ())
    })
    .0
    .unwrap();
    assert_eq!(missing(&doc, &cid), (true, true));
    assert_eq!(
        missing(&doc, &whole),
        (false, false),
        "the entry is still there"
    );
    doc.edit(Origin::User, |t| {
        t.entries()
            .entry(&eid("idea"))?
            .template(Some(&tid(TPL_NOTE)))
            .map(|_| ())
    })
    .0
    .unwrap();
    assert_eq!(missing(&doc, &cid), (false, false));
}

/// TPL-032: a book someone gave, whose template starts its plot grids with a
/// million rows, opens with no more than can be drawn.
#[test]
fn a_plot_grid_starts_with_no_more_lines_than_can_be_drawn() {
    let (doc, _) = novel_book(79, |t, _| {
        t.template(&tid("tpl-big"))?
            .set_full(&EntryTemplate {
                id: tid("tpl-big"),
                name: "大表".into(),
                mark: None,
                color: None,
                agent: None,
                modules: vec![ModuleSpec::plot_grid(
                    mid("mod-grid"),
                    "情节规划",
                    1_000_000,
                    4_000_000_000,
                )],
                level: false,
                linkable: true,
                settings: LevelSettingsOverride::default(),
                verbs: Vec::new(),
                deleted_at: None,
            })
            .map(|_| ())
    });
    let config = doc.view().template(&tid("tpl-big")).unwrap().modules[0]
        .config
        .clone();
    assert_eq!(
        (config.default_rows, config.default_cols),
        (MAX_PLOT_LINES, MAX_PLOT_LINES)
    );
}

fn relation_fixture() -> (BookDocV3, RelationTypeId, RelationId) {
    let mut book = BookDocV3::create(bid(), 101).unwrap();
    let kind = RelationTypeId::parse("friendship").unwrap();
    let row = RelationId::parse("row").unwrap();
    book.edit(Origin::User, |txn| {
        for entry in ["a", "b", "c", "d", "e"] {
            txn.entries()
                .create(&eid(entry), None, entry, None, false)?;
        }
        txn.relation_type(&kind)?
            .name("盟友")?
            .direction(RelationDirection::Directed)?;
        txn.relation_row(&row)?
            .relation_type(&kind)?
            .member(RelationSide::Left, &eid("a"))?
            .member(RelationSide::Right, &eid("b"))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    (book, kind, row)
}

#[test]
fn concurrent_adds_to_the_same_relation_side_both_survive() {
    let (mut a, _, row) = relation_fixture();
    let snapshot = a.export_snapshot().unwrap();
    let base = a.version();
    let mut b = BookDocV3::load(bid(), 102, &[snapshot]).unwrap();
    for (book, entry) in [(&mut a, "c"), (&mut b, "d")] {
        book.edit(Origin::User, |txn| {
            txn.relation_row(&row)?
                .member(RelationSide::Right, &eid(entry))?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    }
    let left = a.export_updates_since(&base).unwrap();
    let right = b.export_updates_since(&base).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();
    let merged = a.view().relations();
    assert_eq!(merged, b.view().relations());
    assert_eq!(
        merged[0].right,
        [eid("b"), eid("c"), eid("d")].into_iter().collect()
    );
}

#[test]
fn a_concurrent_member_lands_on_only_one_side() {
    let (mut a, _, row) = relation_fixture();
    let snapshot = a.export_snapshot().unwrap();
    let base = a.version();
    let mut b = BookDocV3::load(bid(), 102, &[snapshot]).unwrap();
    for (book, side) in [(&mut a, RelationSide::Left), (&mut b, RelationSide::Right)] {
        book.edit(Origin::User, |txn| {
            txn.relation_row(&row)?.member(side, &eid("c"))?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    }
    let left = a.export_updates_since(&base).unwrap();
    let right = b.export_updates_since(&base).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();
    let merged = a.view().relations();
    assert_eq!(merged, b.view().relations());
    assert!(merged[0].left.contains(&eid("c")) ^ merged[0].right.contains(&eid("c")));
    assert!(merged[0].left.is_disjoint(&merged[0].right));
}

#[test]
fn purge_prunes_members_and_empty_rows_without_purging_the_relation() {
    let (mut doc, kind, row) = relation_fixture();
    doc.edit(Origin::User, |txn| {
        txn.relation_row(&row)?
            .member(RelationSide::Right, &eid("c"))?;
        txn.entries().delete_keep_children(&eid("b"))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view().relations_raw()[0].right,
        [eid("c")].into_iter().collect()
    );
    doc.edit(Origin::User, |txn| txn.entries().purge_subtree(&eid("c")))
        .0
        .unwrap();
    assert!(doc.view().relations_raw().is_empty());
    assert!(doc.view().relation_type(&kind).is_some());
}

#[test]
fn a_relation_row_without_its_definition_does_not_project() {
    let (mut doc, kind, row) = relation_fixture();
    doc.edit(Origin::Sync, |txn| {
        txn.purge(CollectionV3::RelationTypes, kind.as_str())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().relations_raw()[0].id, row);
    assert!(doc.view().relations().is_empty());
}

#[test]
fn concurrent_disjoint_linked_text_edits_keep_both_additions_and_the_entry_mark() {
    let (mut a, kind, _) = relation_fixture();
    let comment = CommentId::parse("comment").unwrap();
    let text = |words: &str, start| LinkedText {
        text: words.to_owned(),
        links: vec![EntryTextLink {
            start,
            end: start + 1,
            entry: eid("b"),
            manual: false,
        }],
    };
    let write = |book: &mut BookDocV3, body: &LinkedText| {
        book.edit(Origin::User, |txn| {
            txn.comment(&comment)?.linked_body(body)?;
            txn.relation_type(&kind)?.description(body)?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    };
    write(&mut a, &text("a b c", 2));
    let base = a.version();
    let mut b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();
    write(&mut a, &text("前 a b c", 4));
    write(&mut b, &text("a b c 后", 2));
    let left = a.export_updates_since(&base).unwrap();
    let right = b.export_updates_since(&base).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();
    let expected = text("前 a b c 后", 4);
    for doc in [&a, &b] {
        assert_eq!(
            doc.view().comment_body_raw(&comment),
            Some(expected.clone())
        );
        assert_eq!(
            doc.view().relation_type_raw(&kind).unwrap().description,
            expected
        );
    }
}

/// `kernel-v5.md` §16: a link of a comment or description picked with @ is
/// stored as such (its own mark beside the entry's) through a write, a sync,
/// a reopen and a change back to automatic; readers drop an automatic link
/// whose entry's own 「自动链接」 is off and keep a picked one.
#[test]
fn linked_text_keeps_links_picked_with_at_and_readers_follow_the_entrys_switch() {
    let (mut a, kind, _) = relation_fixture();
    let comment = CommentId::parse("comment").unwrap();
    let text = |manual: bool| LinkedText {
        text: "a b c".to_owned(),
        links: vec![
            EntryTextLink {
                start: 0,
                end: 1,
                entry: eid("b"),
                manual,
            },
            EntryTextLink {
                start: 2,
                end: 3,
                entry: eid("b"),
                manual: false,
            },
        ],
    };
    let write = |book: &mut BookDocV3, body: &LinkedText| {
        book.edit(Origin::User, |txn| {
            txn.comment(&comment)?.linked_body(body)?;
            txn.relation_type(&kind)?.description(body)?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    };
    write(&mut a, &text(true));
    let b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();
    for doc in [&a, &b] {
        assert_eq!(doc.view().comment_body_raw(&comment), Some(text(true)));
        assert_eq!(
            doc.view().relation_type_raw(&kind).unwrap().description,
            text(true)
        );
    }
    // The entry's switch off: the automatic link reads as text.
    let switch = |book: &mut BookDocV3, on: bool| {
        book.edit(Origin::User, |txn| {
            txn.entries().entry(&eid("b"))?.auto_link(on)?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    };
    switch(&mut a, true);
    let shown = |book: &BookDocV3| {
        book.view()
            .resolve_linked_text(&book.view().comment_body_raw(&comment).unwrap())
            .links
            .iter()
            .map(|l| (l.start, l.manual))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&a), vec![(0, true), (2, false)]);
    switch(&mut a, false);
    assert_eq!(shown(&a), vec![(0, true)]);
    assert_eq!(
        a.view()
            .relation_type(&kind)
            .unwrap()
            .description
            .links
            .len(),
        1
    );
    // Written back as automatic, the mark goes.
    write(&mut a, &text(false));
    assert_eq!(a.view().comment_body_raw(&comment), Some(text(false)));
}

/// SAF-060: 「自动链接」 on for names a whole book uses gives its comments
/// thousands of links. Each of them used to walk the entry tree by itself:
/// the list of comments took 6 s, and quitting waited for it again and again.
#[test]
fn a_list_of_comments_reads_the_entries_once_for_all_their_links() {
    let mut book = BookDocV3::create(bid(), 101).unwrap();
    let body = LinkedText {
        text: "旧".repeat(100),
        links: (0..100)
            .map(|at| EntryTextLink {
                start: at,
                end: at + 1,
                entry: eid(&format!("e{at}")),
                manual: false,
            })
            .collect(),
    };
    book.edit(Origin::User, |txn| {
        for n in 0..300 {
            let id = eid(&format!("e{n}"));
            txn.entries()
                .create(&id, None, &format!("名{n}"), None, false)?;
            txn.entries().entry(&id)?.auto_link(n != 1)?;
        }
        for n in 0..200 {
            let id = CommentId::parse(&format!("c{n}")).unwrap();
            txn.comment(&id)?.linked_body(&body)?;
        }
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    let view = book.view();
    let started = std::time::Instant::now();
    let comments = view.comments();
    let took = started.elapsed();
    assert_eq!(comments.len(), 200);
    for c in &comments {
        // The entries' titles of today, and the one switched off as written.
        assert!(c.body.text.starts_with("名0旧名2名3"), "{}", c.body.text);
        assert_eq!(c.body.links.len(), 99);
    }
    // 20 000 links: about a minute one by one in a debug build.
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}

#[test]
fn concurrent_projection_seeds_choose_one_linked_version_of_the_line() {
    let (mut a, _, _) = relation_fixture();
    let base = a.version();
    let mut b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();
    let doc = DocId::parse("body:a/mod-prose").unwrap();
    let block = BlockId::parse("mark").unwrap();
    let kind = ProjectionKind::Marker;
    let first = LinkedText {
        text: "b first".into(),
        links: vec![EntryTextLink {
            start: 0,
            end: 1,
            entry: eid("b"),
            manual: false,
        }],
    };
    let second = LinkedText::plain("second");
    for (book, body) in [(&mut a, &first), (&mut b, &second)] {
        book.edit(Origin::User, |txn| {
            txn.project_todo(&kind, &doc, &block, body)?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
    }
    let left = a.export_updates_since(&base).unwrap();
    let right = b.export_updates_since(&base).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();
    let id = CommentId::for_projection(&kind, &doc, &block);
    let body = a.view().comment_body_raw(&id).unwrap();
    assert!(body == first || body == second);
    assert_eq!(b.view().comment_body_raw(&id), Some(body));
}

#[test]
fn timeline_hidden_lanes_round_trip_structure_and_field_restore() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let (roots, _) = doc.edit(Origin::User, apply_novel_project_template);
    let roots = roots.unwrap();
    let v_other = TimelineViewId::parse("view-other").unwrap();

    doc.edit(Origin::User, |t| {
        t.entries().create(
            &eid("sl-a"),
            Some(&roots.storylines),
            "主线",
            Some(&tid(TPL_STORYLINE)),
            false,
        )?;
        t.entries().create(
            &eid("sl-b"),
            Some(&roots.storylines),
            "暗线",
            Some(&tid(TPL_STORYLINE)),
            false,
        )?;
        t.timeline_view(&v_other)?
            .name("第二视图")?
            .pos(Some(&PosKey::after(&PosKey::first())))?
            .level(Some(&roots.storylines))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let field_a = TimelineFieldV3::HiddenLane(eid("sl-a"));
    assert_eq!(
        doc.view()
            .timeline_field_snapshot(&roots.narrative_view, &field_a)
            .unwrap(),
        None
    );
    assert_eq!(
        doc.view()
            .timeline_field_restore_state(&roots.narrative_view, &field_a)
            .unwrap(),
        (false, false, None)
    );
    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .set_lane_hidden(&eid("sl-a"), false)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view()
            .timeline_field_restore_state(&roots.narrative_view, &field_a)
            .unwrap(),
        (false, false, None)
    );

    let structure_lanes = |book: &BookDocV3, vid: &TimelineViewId| -> Vec<EntryId> {
        let s = book.view().structure_snapshot();
        let tv = s.timeline_views_map().get(vid).unwrap();
        s.view_lanes(tv).into_iter().map(|e| e.id.clone()).collect()
    };
    assert_eq!(
        structure_lanes(&doc, &roots.narrative_view),
        vec![eid("sl-a"), eid("sl-b")]
    );

    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .set_lane_hidden(&eid("sl-a"), true)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let v = doc.view();
    let tv_main = v.timeline_view(&roots.narrative_view).unwrap();
    let tv_other = v.timeline_view(&v_other).unwrap();
    assert_eq!(
        tv_main.hidden_lanes,
        std::collections::BTreeSet::from([eid("sl-a")])
    );
    assert!(tv_other.hidden_lanes.is_empty());
    assert_eq!(v.timeline_view_lanes(&tv_main), vec![eid("sl-b")]);
    assert_eq!(
        structure_lanes(&doc, &roots.narrative_view),
        vec![eid("sl-b")]
    );
    assert_eq!(
        v.timeline_view_lanes(&tv_other),
        vec![eid("sl-a"), eid("sl-b")]
    );
    assert_eq!(
        structure_lanes(&doc, &v_other),
        vec![eid("sl-a"), eid("sl-b")]
    );
    assert!(v.structure_snapshot().entry(&eid("sl-a")).is_some());

    let snap = v
        .timeline_field_snapshot(&roots.narrative_view, &field_a)
        .unwrap();
    assert_eq!(snap, Some(loro::LoroValue::Bool(true)));
    assert_eq!(
        v.timeline_field_restore_state(&roots.narrative_view, &field_a)
            .unwrap(),
        (true, true, Some(loro::LoroValue::Bool(true)))
    );

    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .restore_field(&field_a, None)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        structure_lanes(&doc, &roots.narrative_view),
        vec![eid("sl-a"), eid("sl-b")]
    );
    assert_eq!(
        doc.view()
            .timeline_field_restore_state(&roots.narrative_view, &field_a)
            .unwrap(),
        (true, false, None)
    );

    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .restore_field(&field_a, snap.as_ref())?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        structure_lanes(&doc, &roots.narrative_view),
        vec![eid("sl-b")]
    );

    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .set_lane_hidden(&eid("sl-a"), false)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        structure_lanes(&doc, &roots.narrative_view),
        vec![eid("sl-a"), eid("sl-b")]
    );

    let base = doc.version();
    let mut peer = BookDocV3::load(bid(), 2, &[doc.export_snapshot().unwrap()]).unwrap();
    doc.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .set_lane_hidden(&eid("sl-a"), true)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    peer.edit(Origin::User, |t| {
        t.timeline_view(&roots.narrative_view)?
            .set_lane_hidden(&eid("sl-b"), true)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    let left = doc.export_updates_since(&base).unwrap();
    let right = peer.export_updates_since(&base).unwrap();
    doc.import(&right, Origin::Sync).unwrap();
    peer.import(&left, Origin::Sync).unwrap();

    let expected = std::collections::BTreeSet::from([eid("sl-a"), eid("sl-b")]);
    assert_eq!(
        doc.view()
            .timeline_view(&roots.narrative_view)
            .unwrap()
            .hidden_lanes,
        expected
    );
    assert_eq!(
        peer.view()
            .timeline_view(&roots.narrative_view)
            .unwrap()
            .hidden_lanes,
        expected
    );
    assert!(structure_lanes(&doc, &roots.narrative_view).is_empty());
}

#[test]
fn rich_comment_round_trips_plain_inline_and_block_styles_and_resolves_links() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let e_live = eid("e-live");
    let e_auto_off = eid("e-auto-off");
    let e_trashed = eid("e-trashed");
    doc.edit(Origin::User, |t| {
        t.entries().create(&e_live, None, "林先生", None, false)?;
        t.entries().entry(&e_live)?.auto_link(true)?;
        t.entries().create(&e_auto_off, None, "苏青", None, false)?;
        t.entries().entry(&e_auto_off)?.auto_link(false)?;
        t.entries()
            .create(&e_trashed, None, "旧角色", None, false)?;
        t.entries().entry(&e_trashed)?.auto_link(true)?;
        t.entries()
            .entry(&e_trashed)?
            .deleted_at(Some(Timestamp(42)))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let plain_cid = CommentId::parse("c-plain").unwrap();
    for sample in ["", "hello", "a\nb", "a\n", "\n"] {
        let rich = RichText::plain(sample);
        doc.edit(Origin::User, |t| {
            t.comment(&plain_cid)?.rich_body(&rich)?;
            Ok::<_, crate::DocError>(())
        })
        .0
        .unwrap();
        assert_eq!(doc.view().comment_body_rich_raw(&plain_cid), Some(rich));
        assert_eq!(
            doc.view().comment_body_raw(&plain_cid),
            Some(LinkedText::plain(sample))
        );
    }

    let inline_cid = CommentId::parse("c-inline").unwrap();
    let inline_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![
                    RichRun {
                        text: "粗体".into(),
                        marks: RichMarks {
                            bold: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "斜体".into(),
                        marks: RichMarks {
                            italic: true,
                            underline: true,
                            strike: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "code".into(),
                        marks: RichMarks {
                            code: true,
                            highlight: Some(String::new()),
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "站点".into(),
                        marks: RichMarks {
                            highlight: Some("yellow".into()),
                            link: Some("https://example.com".into()),
                            ..Default::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![
                    RichRun {
                        text: "林".into(),
                        marks: RichMarks {
                            bold: true,
                            highlight: Some("amber".into()),
                            entity: Some(e_live.as_str().into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "立".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some(e_live.as_str().into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "旧林".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some(e_live.as_str().into()),
                            entity_manual: false,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "苏青".into(),
                        marks: RichMarks {
                            underline: true,
                            entity: Some(e_auto_off.as_str().into()),
                            entity_manual: false,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "旧角色".into(),
                        marks: RichMarks {
                            strike: true,
                            entity: Some(e_trashed.as_str().into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                ],
            },
        ],
    };
    doc.edit(Origin::User, |t| {
        t.comment(&inline_cid)?.rich_body(&inline_rich)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view().comment_body_rich_raw(&inline_cid),
        Some(inline_rich.clone())
    );
    assert_eq!(
        doc.view().comment_body_raw(&inline_cid),
        Some(inline_rich.to_linked())
    );

    let all_entries: std::collections::BTreeMap<EntryId, Entry> = doc
        .view()
        .entries_raw()
        .into_iter()
        .map(|e| (e.id.clone(), e))
        .collect();
    let resolved_on = doc
        .view()
        .read_comment_rich_body(&inline_cid, &all_entries, true)
        .unwrap();
    assert_eq!(
        resolved_on.to_linked(),
        doc.view().resolve_linked_text(&inline_rich.to_linked())
    );
    assert_eq!(
        resolved_on.blocks[1].runs,
        vec![
            RichRun {
                text: "林先生".into(),
                marks: RichMarks {
                    bold: true,
                    highlight: Some("amber".into()),
                    entity: Some(e_live.as_str().into()),
                    entity_manual: true,
                    ..Default::default()
                },
            },
            RichRun {
                text: " ".into(),
                marks: RichMarks::default(),
            },
            RichRun {
                text: "林先生".into(),
                marks: RichMarks {
                    italic: true,
                    entity: Some(e_live.as_str().into()),
                    entity_manual: false,
                    ..Default::default()
                },
            },
            RichRun {
                text: " ".into(),
                marks: RichMarks::default(),
            },
            RichRun {
                text: "苏青".into(),
                marks: RichMarks {
                    underline: true,
                    ..Default::default()
                },
            },
            RichRun {
                text: " ".into(),
                marks: RichMarks::default(),
            },
            RichRun {
                text: "旧角色".into(),
                marks: RichMarks {
                    strike: true,
                    ..Default::default()
                },
            },
        ]
    );
    let resolved_off = doc
        .view()
        .read_comment_rich_body(&inline_cid, &all_entries, false)
        .unwrap();
    assert_eq!(resolved_off.blocks[1].runs[0].text, "林先生");
    assert_eq!(
        resolved_off.blocks[1].runs[0].marks.entity.as_deref(),
        Some(e_live.as_str())
    );
    assert_eq!(resolved_off.blocks[1].runs[2].text, "旧林");
    assert!(resolved_off.blocks[1].runs[2].marks.italic);
    assert_eq!(resolved_off.blocks[1].runs[2].marks.entity, None);

    let block_cid = CommentId::parse("c-block").unwrap();
    let block_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    indent: 2,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "引用一句".into(),
                    marks: RichMarks {
                        bold: true,
                        ..Default::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Bullet),
                    list_level: 1,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "嵌套项目".into(),
                    marks: RichMarks::default(),
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Ordered),
                    list_level: 0,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "有序条目".into(),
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
                    text: "已完成".into(),
                    marks: RichMarks {
                        entity: Some(e_live.as_str().into()),
                        entity_manual: true,
                        ..Default::default()
                    },
                }],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    list_level: 0,
                    checked: false,
                    ..Default::default()
                },
                runs: Vec::new(),
            },
            RichBlock::default(),
        ],
    };
    doc.edit(Origin::User, |t| {
        t.comment(&block_cid)?.rich_body(&block_rich)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    let reloaded = BookDocV3::load(bid(), 2, &[doc.export_snapshot().unwrap()]).unwrap();
    for book in [&doc, &reloaded] {
        assert_eq!(
            book.view().comment_body_rich_raw(&block_cid),
            Some(block_rich.clone())
        );
        assert_eq!(
            book.view().comment_body_raw(&block_cid),
            Some(block_rich.to_linked())
        );
    }

    doc.edit(Origin::User, |t| {
        t.comment(&block_cid)?
            .rich_body(&RichText::plain("回退纯文本"))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view().comment_body_rich_raw(&block_cid),
        Some(RichText::plain("回退纯文本"))
    );
    assert_eq!(
        doc.view().comment_body_raw(&block_cid),
        Some(LinkedText::plain("回退纯文本"))
    );
}

#[test]
fn rich_comment_is_backwards_compatible_with_plain_linked_text_reads_and_updates() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let e_a = eid("e-a");
    let e_b = eid("e-b");
    doc.edit(Origin::User, |t| {
        t.entries().create(&e_a, None, "林立", None, false)?;
        t.entries().entry(&e_a)?.auto_link(true)?;
        t.entries().create(&e_b, None, "苏青", None, false)?;
        t.entries().entry(&e_b)?.auto_link(true)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let cid = CommentId::parse("c-compat").unwrap();
    let initial = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "重点".into(),
                        marks: RichMarks {
                            bold: true,
                            highlight: Some("yellow".into()),
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "看林立".into(),
                        marks: RichMarks::default(),
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    list_level: 1,
                    checked: true,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "联系苏青".into(),
                    marks: RichMarks {
                        italic: true,
                        ..Default::default()
                    },
                }],
            },
        ],
    };
    doc.edit(Origin::User, |t| {
        t.comment(&cid)?.rich_body(&initial)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let raw_linked = doc.view().comment_body_raw(&cid).unwrap();
    assert_eq!(raw_linked, LinkedText::plain("重点看林立\n联系苏青"));
    assert_eq!(doc.view().comment(&cid).unwrap().body, raw_linked);

    let backfilled = LinkedText {
        text: "重点看林立\n联系苏青".into(),
        links: vec![
            EntryTextLink {
                start: 3,
                end: 5,
                entry: e_a.clone(),
                manual: false,
            },
            EntryTextLink {
                start: 8,
                end: 10,
                entry: e_b.clone(),
                manual: false,
            },
        ],
    };
    doc.edit(Origin::User, |t| {
        t.comment(&cid)?.linked_body(&backfilled)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().comment_body_raw(&cid), Some(backfilled.clone()));
    let after_backfill = doc.view().comment_body_rich_raw(&cid).unwrap();
    assert_eq!(after_backfill.blocks.len(), 2);
    assert_eq!(after_backfill.blocks[0].style, initial.blocks[0].style);
    assert_eq!(after_backfill.blocks[1].style, initial.blocks[1].style);
    assert_eq!(
        after_backfill.blocks[0].runs[0],
        RichRun {
            text: "重点".into(),
            marks: RichMarks {
                bold: true,
                highlight: Some("yellow".into()),
                ..Default::default()
            },
        }
    );
    assert_eq!(
        after_backfill.blocks[0].runs[2],
        RichRun {
            text: "林立".into(),
            marks: RichMarks {
                entity: Some(e_a.as_str().into()),
                entity_manual: false,
                ..Default::default()
            },
        }
    );
    assert_eq!(
        after_backfill.blocks[1].runs[1],
        RichRun {
            text: "苏青".into(),
            marks: RichMarks {
                italic: true,
                entity: Some(e_b.as_str().into()),
                entity_manual: false,
                ..Default::default()
            },
        }
    );

    let appended = LinkedText {
        text: "重点看林立\n联系苏青\n补充一行".into(),
        links: backfilled.links.clone(),
    };
    doc.edit(Origin::User, |t| {
        t.comment(&cid)?.linked_body(&appended)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().comment_body_raw(&cid), Some(appended));
    let after_append = doc.view().comment_body_rich_raw(&cid).unwrap();
    assert_eq!(after_append.blocks.len(), 3);
    assert!(after_append.blocks[0].style.quote);
    assert!(after_append.blocks[0].runs[0].marks.bold);
    assert_eq!(after_append.blocks[1].style.list, Some(RichListKind::Task));
    assert!(after_append.blocks[1].style.checked);
    assert_eq!(after_append.blocks[2].runs[0].text, "补充一行");
}

#[test]
fn concurrent_two_device_rich_comment_edits_merge_losslessly() {
    let mut a = BookDocV3::create(bid(), 101).unwrap();
    let cid = CommentId::parse("c-merge").unwrap();
    let seed = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: false,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "alpha beta".into(),
                    marks: RichMarks::default(),
                }],
            },
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![RichRun {
                    text: "second".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };
    a.edit(Origin::User, |t| {
        t.comment(&cid)?
            .status(&dr_model::kind::CommentStatus::Open)?
            .rich_body(&seed)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let base = a.version();
    let mut b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();

    let a_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "pre ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "alpha".into(),
                        marks: RichMarks {
                            bold: true,
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: " beta".into(),
                        marks: RichMarks::default(),
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![RichRun {
                    text: "second".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };
    let b_rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    checked: false,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "alpha ".into(),
                        marks: RichMarks::default(),
                    },
                    RichRun {
                        text: "beta".into(),
                        marks: RichMarks {
                            italic: true,
                            ..Default::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle::default(),
                runs: vec![RichRun {
                    text: "second post".into(),
                    marks: RichMarks::default(),
                }],
            },
        ],
    };
    a.edit(Origin::User, |t| {
        t.comment(&cid)?.rich_body(&a_rich)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    b.edit(Origin::User, |t| {
        t.comment(&cid)?
            .status(&dr_model::kind::CommentStatus::Resolved)?
            .author_name(Some("Alice"))?
            .rich_body(&b_rich)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();

    let left = a.export_updates_since(&base).unwrap();
    let right = b.export_updates_since(&base).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();

    let merged_a = a.view().comment_body_rich_raw(&cid).unwrap();
    let merged_b = b.view().comment_body_rich_raw(&cid).unwrap();
    assert_eq!(merged_a, merged_b);
    assert_eq!(merged_a.plain_text(), "pre alpha beta\nsecond post");
    assert_eq!(merged_a.blocks[0].style.list, Some(RichListKind::Task));
    assert!(merged_a.blocks[0].style.checked);
    assert!(
        merged_a.blocks[0]
            .runs
            .iter()
            .any(|r| r.text == "alpha" && r.marks.bold)
    );
    assert!(
        merged_a.blocks[0]
            .runs
            .iter()
            .any(|r| r.text == "beta" && r.marks.italic)
    );
    for book in [&a, &b] {
        let comment = book.view().comment(&cid).unwrap();
        assert_eq!(comment.status, dr_model::kind::CommentStatus::Resolved);
        assert_eq!(comment.author_name.as_deref(), Some("Alice"));
        assert_eq!(comment.body.text, "pre alpha beta\nsecond post");
    }
}

#[test]
fn restore_shared_records_at_restores_deleted_and_modified_rich_comment_losslessly() {
    let mut doc = BookDocV3::create(bid(), 1).unwrap();
    let target = eid("e-target");
    let cid = CommentId::parse("c-restore").unwrap();
    let rich = RichText {
        blocks: vec![
            RichBlock {
                style: RichBlockStyle {
                    quote: true,
                    ..Default::default()
                },
                runs: vec![
                    RichRun {
                        text: "关键".into(),
                        marks: RichMarks {
                            bold: true,
                            highlight: Some("yellow".into()),
                            ..Default::default()
                        },
                    },
                    RichRun {
                        text: "角色".into(),
                        marks: RichMarks {
                            italic: true,
                            entity: Some(target.as_str().into()),
                            entity_manual: true,
                            ..Default::default()
                        },
                    },
                ],
            },
            RichBlock {
                style: RichBlockStyle {
                    list: Some(RichListKind::Task),
                    list_level: 1,
                    checked: true,
                    ..Default::default()
                },
                runs: vec![RichRun {
                    text: "核对链接".into(),
                    marks: RichMarks {
                        link: Some("https://example.org".into()),
                        ..Default::default()
                    },
                }],
            },
        ],
    };
    doc.edit(Origin::User, |t| {
        t.entries().create(&target, None, "角色", None, false)?;
        t.comment(&cid)?
            .status(&dr_model::kind::CommentStatus::Open)?
            .rich_body(&rich)?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    let before = doc.frontiers();
    let snapshot = doc.export_snapshot().unwrap();
    let old = BookReaderV3::load_at(bid(), &[snapshot], &before).unwrap();

    doc.edit(Origin::User, |t| {
        t.comment(&cid)?.rich_body(&RichText::plain("已改写"))?;
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    assert_eq!(
        doc.view().comment_body_rich_raw(&cid),
        Some(RichText::plain("已改写"))
    );
    doc.edit(Origin::User, |t| {
        t.restore_shared_records_at(&[(CollectionV3::Comments, cid.to_string())], &old.view())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().comment_body_rich_raw(&cid), Some(rich.clone()));

    doc.edit(Origin::User, |t| {
        t.purge(CollectionV3::Comments, cid.as_str())
    })
    .0
    .unwrap();
    assert!(doc.view().comment(&cid).is_none());
    doc.edit(Origin::User, |t| {
        t.restore_shared_records_at(&[(CollectionV3::Comments, cid.to_string())], &old.view())
    })
    .0
    .unwrap();
    assert_eq!(doc.view().comment_body_rich_raw(&cid), Some(rich.clone()));
    assert_eq!(doc.view().comment_body_raw(&cid), Some(rich.to_linked()));
}

/// 卷甲 (`v1`) in 书稿 (`m`) with a chapter each side has, on two devices.
fn volume_on_two_devices() -> (BookDocV3, BookDocV3) {
    let mut a = BookDocV3::create(bid(), 101).unwrap();
    a.edit(Origin::User, |txn| {
        let entries = txn.entries();
        for (id, parent, title) in [
            ("m", None, "书稿"),
            ("v0", Some("m"), "卷甲"),
            ("v1", Some("m"), "卷乙"),
            ("c1", Some("v1"), "第一章"),
        ] {
            entries.create(
                &eid(id),
                parent.map(eid).as_ref(),
                title,
                None,
                !id.starts_with('c'),
            )?;
        }
        Ok::<_, crate::DocError>(())
    })
    .0
    .unwrap();
    let b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();
    (a, b)
}

fn exchange(a: &mut BookDocV3, b: &mut BookDocV3) {
    let left = a.export_updates_since(&b.version()).unwrap();
    let right = b.export_updates_since(&a.version()).unwrap();
    a.import(&right, Origin::Sync).unwrap();
    b.import(&left, Origin::Sync).unwrap();
}

/// SYN-006: a volume is deleted for good on one device while another, offline,
/// writes a chapter in it and moves one there. Both come one level up; what
/// was seen in the volume stays deleted, and both devices end the same.
#[test]
fn what_was_put_into_an_entry_deleted_for_good_elsewhere_lives_on() {
    let (mut a, mut b) = volume_on_two_devices();
    a.edit(Origin::User, |txn| {
        txn.entries()
            .purge_entries(&[eid("v1"), eid("c1")].into(), Some(&eid("m")))
    })
    .0
    .unwrap();
    b.edit(Origin::User, |txn| {
        let entries = txn.entries();
        entries.create(&eid("c2"), Some(&eid("v1")), "火车上写的", None, true)?;
        entries.create(&eid("n"), Some(&eid("c2")), "附记", None, false)?;
        entries.create(&eid("c3"), Some(&eid("v0")), "挪进去的", None, false)?;
        entries.move_to(&eid("c3"), Some(&eid("v1")))
    })
    .0
    .unwrap();
    // It is found again after a restart too.
    exchange(&mut a, &mut b);
    let mut c = BookDocV3::load(bid(), 103, &[a.export_snapshot().unwrap()]).unwrap();
    for doc in [&mut a, &mut b, &mut c] {
        assert!(doc.view().entry_raw(&eid("c2")).is_none());
        let (plan, committed) = doc.repair().unwrap();
        assert!(committed.is_some());
        let rescued: Vec<_> = plan
            .rescued
            .iter()
            .map(|r| {
                (
                    r.id.as_str(),
                    r.title.as_str(),
                    r.from.as_str(),
                    r.home.clone(),
                )
            })
            .collect();
        assert_eq!(
            rescued,
            [
                ("c2", "火车上写的", "卷乙", Some(eid("m"))),
                ("c3", "挪进去的", "卷乙", Some(eid("m"))),
            ]
        );
        assert!(!doc.view().needs_repair());
    }
    exchange(&mut a, &mut b);
    exchange(&mut b, &mut c);
    exchange(&mut a, &mut b);
    let shape = |doc: &BookDocV3| -> Vec<(String, Option<String>)> {
        doc.view()
            .entries_raw()
            .into_iter()
            .map(|e| (e.id.to_string(), e.parent.map(|p| p.to_string())))
            .collect()
    };
    let under = |id: &str, parent: &str| (id.to_owned(), Some(parent.to_owned()));
    for doc in [&a, &b, &c] {
        assert!(!doc.view().needs_repair());
        let mut shape = shape(doc);
        shape.sort();
        assert_eq!(
            shape,
            [
                under("c2", "m"),
                under("c3", "m"),
                ("m".to_owned(), None),
                under("n", "c2"),
                under("v0", "m"),
            ]
        );
    }
    assert_eq!(shape(&a), shape(&b));
    assert_eq!(shape(&a), shape(&c));
}

/// SYN-006: the chapters `a` deletes for good with the volume, whose bodies
/// go too, were only put in another order meanwhile by `b`, into another
/// level of it, or into one `b` just made there. They go with the volume,
/// and only what was new to `a` lives on.
#[test]
fn what_was_only_moved_about_in_an_entry_deleted_for_good_goes_with_it() {
    let mut a = BookDocV3::create(bid(), 101).unwrap();
    a.edit(Origin::User, |txn| {
        let entries = txn.entries();
        // `c0` was there before the volume it was put into later.
        for (id, parent) in [
            ("m", None),
            ("c0", Some("m")),
            ("o", Some("m")),
            ("v1", Some("m")),
            ("w1", Some("v1")),
            ("c1", Some("v1")),
            ("c2", Some("v1")),
            ("c3", Some("v1")),
            ("c4", Some("w1")),
        ] {
            entries.create(&eid(id), parent.map(eid).as_ref(), id, None, true)?;
        }
        entries.move_to(&eid("c0"), Some(&eid("v1")))
    })
    .0
    .unwrap();
    let mut b = BookDocV3::load(bid(), 102, &[a.export_snapshot().unwrap()]).unwrap();
    let gone = ["v1", "w1", "c0", "c1", "c2", "c3", "c4"];
    a.edit(Origin::User, |txn| {
        txn.entries()
            .purge_entries(&gone.map(eid).into(), Some(&eid("m")))
    })
    .0
    .unwrap();
    b.edit(Origin::User, |txn| {
        let entries = txn.entries();
        entries.move_to(&eid("c0"), Some(&eid("v1")))?;
        entries.move_to(&eid("c1"), Some(&eid("v1")))?;
        entries.move_to(&eid("c2"), Some(&eid("w1")))?;
        entries.create(&eid("w2"), Some(&eid("v1")), "w2", None, true)?;
        entries.move_to(&eid("c3"), Some(&eid("w2")))?;
        // New in what goes, and there before but not in the volume.
        entries.create(&eid("n"), Some(&eid("c1")), "n", None, false)?;
        entries.move_to(&eid("o"), Some(&eid("c4")))
    })
    .0
    .unwrap();
    exchange(&mut a, &mut b);
    let mut c = BookDocV3::load(bid(), 103, &[a.export_snapshot().unwrap()]).unwrap();
    for doc in [&mut a, &mut b, &mut c] {
        let (plan, _) = doc.repair().unwrap();
        let mut rescued: Vec<_> = plan
            .rescued
            .iter()
            .map(|r| (r.id.as_str(), r.home.clone()))
            .collect();
        rescued.sort();
        let home = Some(eid("m"));
        assert_eq!(
            rescued,
            [("n", home.clone()), ("o", home.clone()), ("w2", home)]
        );
        let gone: BTreeSet<_> = plan.gone.iter().map(|g| g.title.as_str()).collect();
        assert!(gone.is_superset(&["c1", "c2", "c3"].into()), "{gone:?}");
        assert!(gone.is_subset(&["c0", "c1", "c2", "c3"].into()), "{gone:?}");
        assert!(!doc.view().needs_repair());
        // Another device puts something into one of those that went.
        assert_eq!(
            doc.view().title_even_gone(&eid("c1")).as_deref(),
            Some("c1")
        );
    }
    let mut late = BookDocV3::load(bid(), 104, &[a.export_snapshot().unwrap()]).unwrap();
    exchange(&mut a, &mut b);
    exchange(&mut b, &mut c);
    exchange(&mut a, &mut b);
    exchange(&mut a, &mut late);
    for doc in [&a, &b, &c, &late] {
        assert!(!doc.view().needs_repair());
        let mut shape: Vec<_> = doc
            .view()
            .entries_raw()
            .into_iter()
            .map(|e| (e.id.to_string(), e.parent.map(|p| p.to_string())))
            .collect();
        shape.sort();
        let under = |id: &str| (id.to_owned(), Some("m".to_owned()));
        assert_eq!(
            shape,
            [("m".to_owned(), None), under("n"), under("o"), under("w2")]
        );
    }
}

/// A device that was away longest puts a chapter into one that went with a
/// volume deleted for good: it comes to where the volume was.
#[test]
fn what_was_put_into_one_that_went_comes_to_where_the_volume_was() {
    let (mut a, mut b) = volume_on_two_devices();
    let mut late = BookDocV3::load(bid(), 103, &[a.export_snapshot().unwrap()]).unwrap();
    a.edit(Origin::User, |txn| {
        txn.entries()
            .purge_entries(&[eid("v1"), eid("c1")].into(), Some(&eid("m")))
    })
    .0
    .unwrap();
    b.edit(Origin::User, |txn| {
        txn.entries().move_to(&eid("c1"), Some(&eid("v1")))
    })
    .0
    .unwrap();
    late.edit(Origin::User, |txn| {
        txn.entries()
            .create(&eid("x"), Some(&eid("c1")), "晚到的", None, false)
    })
    .0
    .unwrap();
    exchange(&mut a, &mut b);
    b.repair().unwrap();
    exchange(&mut b, &mut late);
    let (plan, _) = b.repair().unwrap();
    assert_eq!(plan.rescued.len(), 1);
    assert_eq!(plan.rescued[0].home, Some(eid("m")));
    assert!(plan.gone.is_empty());
}

/// Deleted for good with everything in it, and nothing unseen: nothing comes back.
#[test]
fn an_entry_deleted_for_good_takes_what_was_seen_in_it() {
    let (mut a, mut b) = volume_on_two_devices();
    b.edit(Origin::User, |txn| {
        txn.entries()
            .create(&eid("c2"), Some(&eid("v1")), "第二章", None, false)
    })
    .0
    .unwrap();
    exchange(&mut a, &mut b);
    a.edit(Origin::User, |txn| txn.entries().purge_subtree(&eid("v1")))
        .0
        .unwrap();
    exchange(&mut a, &mut b);
    for doc in [&mut a, &mut b] {
        assert!(!doc.view().needs_repair());
        assert_eq!(doc.repair().unwrap().0, RepairPlanV3::default());
        assert!(doc.view().entry_raw(&eid("c2")).is_none());
    }
}
