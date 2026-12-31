//! Actual v3 results versus the independent, read-only inventory. Choices
//! below are synthetic test policy, not decisions for authors' libraries.

mod common;
#[path = "common/v3_manifest.rs"]
mod manifest;

use std::collections::{BTreeMap, BTreeSet};

use common::{v3_fixture as fixture, *};
use dr_doc::peer::random_device_peer;
use dr_doc::prose::ProseDoc;
use dr_doc::v3::novel::*;
use dr_doc::v3::{BookDocV3, BookViewV3};
use dr_import_v1::run::{self, Options, Outcome};
use dr_import_v1::v3::*;
use dr_model::id::*;
use dr_model::kind::*;
use dr_model::v3::*;
use dr_model::{DocId, ProseProfile};
use dr_samples::v3::{self as adapter, AdaptedNames};
use dr_store::{Library, LibraryOptions};

fn tid(s: &str) -> EntryTemplateId {
    EntryTemplateId::parse(s).unwrap()
}
fn mid(s: &str) -> ModuleId {
    ModuleId::parse(s).unwrap()
}
fn eid(s: &str) -> EntryId {
    EntryId::parse(s).unwrap()
}

fn choices() -> MappingChoices {
    MappingChoices {
        profile: Some("test-explicit".into()),
        ..MappingChoices::default()
    }
}

fn entry_id(view: &BookViewV3<'_>, entry: &manifest::Entry) -> EntryId {
    use manifest::Entry::*;
    let root = |template| view.root_entry_by_template(&tid(template)).unwrap().id;
    match entry {
        Manuscript => root(TPL_MANUSCRIPT),
        Ideas => root(TPL_IDEAS),
        Elements => root(TPL_ELEMENTS),
        Storylines => root(TPL_STORYLINES),
        TextMaterials => {
            view.entries_raw()
                .into_iter()
                .find(|e| {
                    e.parent.is_none()
                        && e.template == Some(tid(TPL_GROUP))
                        && e.title == "文本素材"
                })
                .unwrap()
                .id
        }
        Act(id) | Node(id) | IdeaGroup(id) | Category(id) | Element(id) | Storyline(id)
        | MaterialFolder(id) | Material(id) => eid(id),
        ElementGroup { category, name } => {
            view.children_of(Some(&eid(category)))
                .into_iter()
                .find(|e| e.template == Some(tid(TPL_GROUP)) && &e.title == name)
                .unwrap()
                .id
        }
        Unaffiliated => {
            let storylines_root = root(TPL_STORYLINES);
            let authored: BTreeSet<_> = [STORYLINE, fixture::STORYLINE_OTHER]
                .into_iter()
                .map(eid)
                .collect();
            view.children_of(Some(&storylines_root))
                .into_iter()
                .find(|e| {
                    e.template == Some(tid(TPL_STORYLINE))
                        && e.title == "未归属"
                        && !authored.contains(&e.id)
                })
                .unwrap()
                .id
        }
    }
}

fn template_id(template: &manifest::LeafTemplate) -> EntryTemplateId {
    match template {
        manifest::LeafTemplate::Chapter => tid(TPL_CHAPTER),
        manifest::LeafTemplate::Idea => tid(TPL_IDEA),
        manifest::LeafTemplate::Note => tid(TPL_NOTE),
        manifest::LeafTemplate::NotePlain => adapter::plain_note_template(),
        manifest::LeafTemplate::Category(id) => adapter::category_template(id),
        manifest::LeafTemplate::Storyline(id) => adapter::storyline_template(id),
    }
}

fn body_id(view: &BookViewV3<'_>, body: &manifest::Body) -> DocId {
    match body {
        manifest::Body::Leaf(entry) => adapter::body_id(entry_id(view, entry).as_str(), MOD_PROSE),
        manifest::Body::About(entry) => {
            adapter::body_id(entry_id(view, entry).as_str(), MOD_DESCRIPTION)
        }
        manifest::Body::Template(template) => DocId::Template(TemplateId::for_entry_module(
            view.book_id(),
            &template_id(template),
            &mid(MOD_PROSE),
        )),
    }
}

fn options(old: &Old) -> Options {
    let mut options = Options::new("k3-v3-test");
    options.v3 = choices();
    options.old_root = Some(old.root.clone());
    options.verify_history = true;
    // dr-index is still a v2 consumer (K4); v3 bodies/catalog are verified
    // directly through dr-doc here.
    options.index = false;
    options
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

fn load_prose(lib: &Library, id: &DocId) -> ProseDoc {
    let bytes = lib
        .load_copy(&id.to_string())
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    ProseDoc::load(id.clone(), random_device_peer(), &[bytes]).unwrap()
}

fn text(entry: &Entry, key: &str) -> Option<String> {
    entry
        .fields
        .get(&mid(MOD_FIELDS))?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

fn comment_id(old: &str) -> CommentId {
    match old {
        NOTE_TODO => CommentId::for_projection(
            &ProjectionKind::NoteTask,
            &adapter::body_id(NOTE, MOD_PROSE),
            &BlockId::parse("tp1").unwrap(),
        ),
        MARKER_TODO => CommentId::for_projection(
            &ProjectionKind::Marker,
            &adapter::body_id(CHAPTER, MOD_PROSE),
            &BlockId::parse("p2").unwrap(),
        ),
        id => CommentId::parse(id).unwrap(),
    }
}

fn endpoint(
    view: &BookViewV3<'_>,
    endpoint: &manifest::Endpoint,
) -> dr_model::import_v1::EntityRef {
    use manifest::Endpoint::*;
    let (kind, id) = match endpoint {
        Entry(e) => (EntityKind::Entry, entry_id(view, e).to_string()),
        Asset(id) => (EntityKind::Asset, id.clone()),
        Comment(id) => (EntityKind::Comment, comment_id(id).to_string()),
        Patch(id) => (EntityKind::Patch, id.clone()),
        Unresolved { kind, id } => panic!("unexpected unresolved fixture endpoint: {kind}:{id}"),
    };
    dr_model::import_v1::EntityRef::new(kind, id)
}

/// The entry checkpoints of `view`'s book are exactly the 0.1 history rows
/// the import replayed: one per `periodic` history label, at the label's
/// time, body version and book version, each sound by the history
/// commands' own rules, with the import's reason, its history the content
/// its manifest fingerprints. Nothing but the genesis and the import peer
/// wrote the document.
fn imported_checkpoints_match_the_history_labels(view: &BookViewV3<'_>, lib: &Library) {
    use dr_workspace::commands::v3::snapshots::{self as api, EntryIn};
    use dr_workspace::naming::{frontiers_from_hex, frontiers_hex};
    let book = view.book_id().clone();
    let id = format!("checkpoints:{book}");
    let h = lib.open_doc(&id, dr_store::OpenDoc::Existing).unwrap();
    let b = book.clone();
    let (manifests, vv) = h
        .read(move |d| {
            let m = dr_doc::side::BorrowedCheckpoints::new(d, &b)
                .unwrap()
                .view()
                .entry_checkpoints();
            (m, d.oplog_vv())
        })
        .unwrap();
    h.close();
    let genesis = dr_doc::side::CheckpointsDoc::create(book.clone(), random_device_peer())
        .unwrap()
        .version();
    let import_peer = dr_doc::peer::import_peer(&id);
    for peer in vv.keys() {
        assert!(
            genesis.get(peer).is_some() || *peer == import_peer,
            "peer {peer} wrote {id}"
        );
    }
    let mut labels = Vec::new();
    for info in lib.docs(Some(book.as_str()), None).unwrap() {
        if matches!(DocId::parse(&info.doc_id), Ok(DocId::Body(_))) {
            for l in lib.history(&info.doc_id).unwrap() {
                if l.label == dr_store::history::labels::PERIODIC {
                    labels.push(l);
                }
            }
        }
    }
    assert_eq!(manifests.len(), labels.len(), "{manifests:?}");
    let mut matched = BTreeSet::new();
    for (key, value) in &manifests {
        let owner: serde_json::Value = serde_json::from_str(value).unwrap();
        let target = EntryIn {
            book: book.to_string(),
            entry: owner["entry"].as_str().unwrap().to_owned(),
        };
        let p = api::checked_checkpoint(value, &target, key).unwrap();
        assert!(key.starts_with("import-v1:"), "{key}");
        assert_eq!(p.reason, "import");
        let label = labels
            .iter()
            .find(|l| {
                l.ts == p.ts
                    && p.bodies.get(&l.doc_id) == Some(&frontiers_hex(&l.frontiers))
                    && l.book_frontiers.as_ref().map(frontiers_hex).as_ref()
                        == Some(&p.book_version)
            })
            .unwrap_or_else(|| panic!("{key}: no history label at its versions"));
        assert!(matched.insert(label.id), "{key}: a label matched twice");
        let mut docs = BTreeMap::new();
        for (doc, version) in std::iter::once((format!("book:{book}"), p.book_version.clone()))
            .chain(p.bodies.clone())
        {
            let at = frontiers_from_hex(&version).unwrap();
            docs.insert(doc.clone(), lib.load_copy_at(&doc, &at).unwrap());
        }
        assert!(api::checkpoint_history_matches(&docs, &target, &p.content_hash).unwrap());
    }
}

fn compare(view: &BookViewV3<'_>, expected: &manifest::Manifest, lib: &Library) {
    adapter::validate(view).unwrap();
    let counts = expected.counts();
    assert_eq!(view.entries_raw().len(), counts.levels + counts.leaves);
    assert_eq!(
        view.meta().schema_version,
        dr_doc::schema::BOOK_SCHEMA_VERSION
    );
    let proj = view.project();
    // The book reads from the root: no start is written.
    assert!(proj.book.is_some());
    // No Tab mounts a view, and every lane takes entries from elsewhere
    // (DV, 2026-11-16).
    let snapshot = view.structure_snapshot();
    assert!(
        proj.tabs
            .iter()
            .all(|t| snapshot.is_valid_tab_mount(&t.mount)),
        "{:?}",
        proj.tabs
    );
    for tv in &view.timeline_views_raw() {
        // 2026-12-04 作者定：视图绑一个层级 — the lanes are the entries living
        // in the level the view binds, so the level is what must hold up.
        if let Some(level) = tv.level.as_ref() {
            assert!(
                dr_model::v3::check_view_level(level, snapshot.entries_map()).is_ok(),
                "level {level}"
            );
        }
        for lane in view.timeline_view_lanes(tv) {
            assert!(
                dr_model::v3::check_timeline_lane(tv, &lane, snapshot.entries_map()).is_ok(),
                "lane {lane}"
            );
        }
    }
    assert_eq!(
        outermost_with_prose(view.structure_snapshot().book_sequence())
            .into_iter()
            .map(|e| e.entry.clone())
            .collect::<Vec<_>>()
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        [
            fixture::CHAPTER_BEFORE,
            CHAPTER,
            fixture::CHAPTER_UNPLACED,
            fixture::CHAPTER_UNAFFILIATED
        ]
    );
    assert_eq!(
        view.children_of(Some(&entry_id(view, &manifest::Entry::Manuscript)))
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        [fixture::CHAPTER_BEFORE, "act-1", "act-2"]
    );
    let book_cfg = proj.book.as_ref().expect("imported book config");
    assert_eq!(book_cfg.word_target_set, expected.settings.word_target);
    assert_eq!(
        book_cfg.daily_word_target_set,
        expected.settings.daily_word_target
    );
    let layout_positions = {
        let h = lib
            .open_doc(
                &format!("layout:{}", view.book_id()),
                dr_store::OpenDoc::Existing,
            )
            .unwrap();
        let b = view.book_id().clone();
        let all = h
            .read(move |d| {
                dr_doc::side::BorrowedLayout::new(d, &b)
                    .unwrap()
                    .view()
                    .all_positions()
            })
            .unwrap();
        h.close();
        all
    };
    for level in &expected.levels {
        let actual = view.entry(&entry_id(view, &level.entry)).unwrap();
        assert_eq!(actual.title, level.title, "{:?}", level.entry);
        assert_eq!(
            actual.parent,
            level.parent.as_ref().map(|e| entry_id(view, e)),
            "{:?}",
            level.entry
        );
        assert_eq!(actual.is_level(), level.is_level, "{:?}", level.entry);
        assert_eq!(
            actual.accepts_members(&view.templates_map()),
            level.accept,
            "{:?}",
            level.entry
        );
        if let Some(template) = &level.default_leaf {
            assert_eq!(
                view.level_settings(Some(&actual.id)).default_template,
                Some(template_id(template))
            );
        }
        if let Some(color) = &level.color {
            assert_eq!(text(&actual, "color").as_ref(), Some(color));
        }
        if let Some(manifest::Layout::Grid { x, y, .. }) = &level.layout {
            let scope = actual.parent.as_ref().map(|p| p.as_str()).unwrap_or("root");
            let got = layout_positions
                .get(&format!("{scope}/grid"))
                .and_then(|m| m.get(&actual.id))
                .copied();
            assert_eq!(got, x.zip(*y).map(|(gx, gy)| (gx as f64, gy as f64)));
        }
    }
    let storylines_root = entry_id(view, &manifest::Entry::Storylines);
    let manuscript_root = entry_id(view, &manifest::Entry::Manuscript);
    let unaffiliated_id = entry_id(view, &manifest::Entry::Unaffiliated);
    assert_eq!(
        view.children_of(Some(&storylines_root))
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>(),
        [
            eid(fixture::STORYLINE_OTHER),
            eid(STORYLINE),
            unaffiliated_id.clone(),
        ]
    );
    assert_eq!(
        view.level_settings(Some(&unaffiliated_id)).home,
        Some(manuscript_root)
    );
    let type_records = &expected.source_rows["entity_relation_type"];
    let association = view
        .relation_types_raw()
        .into_iter()
        .find(|t| t.name == "关联")
        .expect("ordinary type for the fixture's note association");
    assert_eq!(association.direction, RelationDirection::Directed);
    assert_eq!(association.description, LinkedText::default());
    let generic = dr_doc::catalog::generic_relation_type_id(view.book_id());
    assert_ne!(association.id, generic);
    let author_types: Vec<_> = type_records
        .iter()
        .filter(|row| row["system_key"] != "generic-association")
        .collect();
    assert_eq!(view.relation_types_raw().len(), author_types.len() + 1);
    for row in author_types {
        let id = RelationTypeId::parse(row["id"].as_str().unwrap()).unwrap();
        let actual = view.relation_type_raw(&id).unwrap();
        assert_eq!(actual.name, row["name"].as_str().unwrap());
        assert_eq!(
            actual.description,
            LinkedText::plain(row["description"].as_str().unwrap())
        );
        assert_eq!(
            serde_json::to_value(actual.direction).unwrap(),
            row["orientation"]
        );
    }
    for leaf in &expected.leaves {
        let actual = view.entry(&entry_id(view, &leaf.entry)).unwrap();
        assert!(
            !actual.is_level(),
            "{:?} must keep its level switch off",
            leaf.entry
        );
        assert_eq!(actual.title, leaf.title);
        assert_eq!(actual.parent, leaf.home.as_ref().map(|e| entry_id(view, e)));
        assert_eq!(actual.template, leaf.template.as_ref().map(template_id));
        if matches!(leaf.entry, manifest::Entry::Material(_)) {
            assert_eq!(text(&actual, "summary"), None);
        } else {
            assert_eq!(
                text(&actual, "summary").as_deref(),
                Some(leaf.summary.as_str())
            );
        }
        if let Some(status) = &leaf.status {
            assert_eq!(text(&actual, "status").as_ref(), Some(status));
        }
        if !leaf.aliases.is_empty() {
            let FieldValue::List(aliases) = &actual.fields[&mid(MOD_FIELDS)]["aliases"] else {
                panic!("aliases field")
            };
            assert_eq!(
                aliases.iter().collect::<BTreeSet<_>>(),
                leaf.aliases.iter().collect::<BTreeSet<_>>()
            );
        }
        if let Some(portrait) = &leaf.portrait {
            assert_eq!(text(&actual, "portrait").as_ref(), Some(portrait));
        }
        let kv = actual.kv.get(&mid(MOD_KV)).cloned().unwrap_or_default();
        assert_eq!(
            kv.iter().map(|f| (&f.key, &f.value)).collect::<Vec<_>>(),
            leaf.kv
                .iter()
                .map(|f| (&f.name, &f.value))
                .collect::<Vec<_>>()
        );
        let template = actual
            .template
            .as_ref()
            .and_then(|id| view.template(id))
            .unwrap();
        for field in &leaf.fields {
            let definition = template
                .modules
                .iter()
                .flat_map(|m| &m.config.defs)
                .find(|d| d.name == field.name)
                .unwrap();
            assert_eq!(text(&actual, &definition.id).as_ref(), Some(&field.value));
        }
        match leaf.layout {
            Some(manifest::Layout::Board(x, y)) => {
                let scope = actual.parent.as_ref().map(|p| p.as_str()).unwrap_or("root");
                assert_eq!(
                    layout_positions
                        .get(&format!("{scope}/board"))
                        .and_then(|m| m.get(&actual.id))
                        .copied(),
                    Some((x, y))
                );
            }
            // 0.1's relation-graph pin is not carried over (2026-12-06:
            // the filled column's relation canvas is gone).
            Some(manifest::Layout::Graph(..)) => {
                assert!(
                    layout_positions
                        .get("root/relation_graph")
                        .is_none_or(|m| !m.contains_key(&actual.id))
                );
            }
            _ => {}
        }
    }
    for template in &expected.leaf_templates {
        let actual = view.template(&template_id(&template.template)).unwrap();
        assert!(!actual.level);
        assert_eq!(actual.name, template.name);
        for field in &template.fields {
            let want_default =
                (!field.value.is_empty()).then(|| FieldValue::Text(field.value.clone()));
            assert!(
                actual
                    .modules
                    .iter()
                    .flat_map(|m| &m.config.defs)
                    .any(|d| d.name == field.name
                        && d.id == field.old_id
                        && d.default_value == want_default)
            );
        }
    }
    let mut memberships: Vec<_> = view
        .memberships_raw()
        .iter()
        .map(|m| {
            (
                m.host.clone(),
                m.member.clone(),
                view.entry(&m.member).unwrap().primary.as_ref() == Some(&m.host),
            )
        })
        .collect();
    memberships.sort();
    let mut want: Vec<_> = expected
        .memberships
        .iter()
        .map(|m| {
            (
                entry_id(view, &m.level),
                entry_id(view, &m.member),
                m.primary,
            )
        })
        .collect();
    want.sort();
    assert_eq!(memberships, want);
    let timelines = view.timeline_views_raw();
    assert_eq!(timelines.len(), 1);
    let timeline = &timelines[0];
    // The view binds a level and its lanes are the entries living there, in
    // the left column's order (2026-12-04 作者定：视图绑一个层级).
    assert_eq!(
        timeline.level.as_ref(),
        Some(&entry_id(view, &expected.default_view.level))
    );
    assert_eq!(
        view.timeline_view_lanes(timeline),
        expected
            .default_view
            .lanes
            .iter()
            .map(|e| entry_id(view, e))
            .collect::<Vec<_>>()
    );
    let mut positions: Vec<_> = timeline
        .placements
        .iter()
        .map(|p| (p.entry.clone(), p.at, p.span))
        .collect();
    positions.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want: Vec<_> = expected
        .default_view
        .placements
        .iter()
        .map(|p| (entry_id(view, &p.entry), p.at, p.span))
        .collect();
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(positions, want);
    for pin in &expected.default_view.pins {
        let actual = timeline
            .pins
            .iter()
            .find(|p| p.id.as_str() == pin.old_id)
            .unwrap();
        assert_eq!(
            (
                actual.at,
                actual.span,
                &actual.label,
                &actual.color,
                &actual.entry
            ),
            (
                pin.at,
                pin.span,
                &pin.label,
                &pin.color,
                &pin.entry.as_ref().map(|e| entry_id(view, e))
            )
        );
    }
    assert_eq!(view.patches().len(), expected.patches.len());
    for patch in &expected.patches {
        let actual = view
            .patches()
            .into_iter()
            .find(|p| p.id.as_str() == patch.old_id)
            .unwrap();
        assert_eq!(actual.entry, entry_id(view, &patch.owner));
        assert_eq!(actual.module, mid(MOD_PATCHES));
        assert_eq!(
            actual.source_entry,
            patch.source.as_ref().and_then(|b| match b {
                manifest::Body::Leaf(e) => Some(entry_id(view, e)),
                _ => None,
            })
        );
        assert_eq!(actual.source_module, Some(mid(MOD_PROSE)));
        let row = expected.source_rows["element_patch"]
            .iter()
            .find(|r| r["id"].as_str() == Some(&patch.old_id))
            .unwrap();
        assert_eq!(actual.title.as_deref(), row["title"].as_str());
        assert_eq!(
            actual.body,
            dr_import_v1::book::plain_text(row["content_json"].as_str().unwrap()).0
        );
        assert_eq!(
            actual.source_text.as_deref(),
            row["source_block_text"].as_str()
        );
    }
    for grid in &expected.plot_grids {
        let actual = view
            .plot_grid(&entry_id(view, &grid.entry), &mid(MOD_PLOT_GRID))
            .unwrap();
        let row = expected.source_rows["plot_grid_document"]
            .iter()
            .find(|r| r["id"].as_str() == Some(&grid.old_id))
            .unwrap();
        assert_eq!(actual.cell_w, row["cell_width"].as_f64().unwrap());
        assert_eq!(actual.cell_h, row["cell_height"].as_f64().unwrap());
        assert_eq!(
            actual.rows.len(),
            expected.source_rows["plot_grid_row"].len()
        );
        assert_eq!(
            actual.cols.len(),
            expected.source_rows["plot_grid_column"].len()
        );
        for row in &expected.source_rows["plot_grid_cell"] {
            assert_eq!(
                actual.cells[&(
                    PlotRowId::parse(row["row_id"].as_str().unwrap()).unwrap(),
                    PlotColId::parse(row["column_id"].as_str().unwrap()).unwrap()
                )],
                row["value"].as_str().unwrap()
            );
        }
    }
    assert_eq!(view.comments().len(), expected.comments.len());
    for comment in &expected.comments {
        let cid = if let Some((block_id, _, _)) = &comment.synthesized_task {
            let doc = body_id(view, comment.body.as_ref().unwrap());
            CommentId::for_projection(
                &ProjectionKind::NoteTask,
                &doc,
                &BlockId::parse(block_id).unwrap(),
            )
        } else {
            comment_id(&comment.old_id)
        };
        let actual = view.comments().into_iter().find(|c| c.id == cid).unwrap();
        assert_eq!(
            actual.target,
            comment.target.as_ref().map(|e| endpoint(view, e))
        );
        assert_eq!(actual.origin.as_str(), comment.origin);
        if let Some(body) = &comment.body
            && let DocId::Body(id) = body_id(view, body)
        {
            assert_eq!(actual.target_module.as_ref(), Some(id.module()));
        }
        if let Some((block_id, want_text, want_checked)) = &comment.synthesized_task {
            assert_eq!(
                actual.target_block.as_ref().map(BlockId::as_str),
                Some(block_id.as_str())
            );
            assert_eq!(
                actual
                    .projection
                    .as_ref()
                    .map(|p| (&p.kind, p.block.as_str())),
                Some((&ProjectionKind::NoteTask, block_id.as_str()))
            );
            assert_eq!(view.comment_body_raw(&cid).unwrap().text, *want_text);
            let want_status = if *want_checked {
                dr_model::kind::CommentStatus::Resolved
            } else {
                dr_model::kind::CommentStatus::Open
            };
            assert_eq!(actual.status, want_status);
            assert_eq!(actual.resolved_at.is_some(), *want_checked);
            continue;
        }
        if let Some(want_body) = &comment.synthesized_material {
            assert_eq!(actual.target_module, None);
            assert_eq!(actual.part, None);
            assert_eq!(actual.origin, CommentOrigin::Manual);
            assert_eq!(actual.author_kind, CommentAuthorKind::User);
            assert_eq!(actual.source, CommentSource::Manual);
            assert_eq!(actual.status, CommentStatus::Resolved);
            assert!(actual.resolved_at.is_some());
            assert_eq!(actual.metadata, None);
            assert_eq!(view.comment_body_raw(&cid).unwrap().text, *want_body);
            continue;
        }
        let row = expected.source_rows["comment"]
            .iter()
            .find(|r| r["id"].as_str() == Some(&comment.old_id))
            .unwrap();
        if actual
            .target
            .as_ref()
            .is_some_and(|t| t.kind == EntityKind::Asset)
        {
            assert_eq!(actual.target_module, None);
            if let Some(want) =
                serde_json::from_str::<serde_json::Value>(row["anchor_json"].as_str().unwrap())
                    .ok()
                    .and_then(|v| v.get("region").cloned())
            {
                // The rectangle itself, not only its kind (DY fix 14).
                let Some(CommentPart::Region { region }) = &actual.part else {
                    panic!("{} is a region comment: {:?}", comment.old_id, actual.part);
                };
                let f = |k: &str| want[k].as_f64().unwrap();
                assert_eq!(
                    (region.x, region.y, region.w, region.h),
                    (f("x"), f("y"), f("w"), f("h")),
                    "{}",
                    comment.old_id
                );
                assert_eq!(
                    region.page,
                    want["page"].as_u64().map(|p| p as u32),
                    "{}",
                    comment.old_id
                );
            }
        }
        assert_eq!(
            view.comment_body_raw(&cid).unwrap().text,
            dr_import_v1::book::plain_text(row["body_json"].as_str().unwrap()).0
        );
        assert_eq!(actual.metadata.as_deref(), row["metadata_json"].as_str());
    }
    let expected_pairs: BTreeSet<_> = expected
        .relations
        .iter()
        .filter_map(|relation| {
            let (manifest::Endpoint::Entry(left), manifest::Endpoint::Entry(right)) =
                (&relation.from, &relation.to)
            else {
                return None;
            };
            let built_in = type_records.iter().any(|row| {
                row["id"] == relation.relation_type && row["system_key"] == "generic-association"
            });
            let (mut left, mut right) = (entry_id(view, left), entry_id(view, right));
            if !built_in && relation.orientation == "symmetric" && right < left {
                std::mem::swap(&mut left, &mut right);
            }
            let ty = if built_in {
                association.id.to_string()
            } else {
                relation.relation_type.clone()
            };
            Some((ty, left, right))
        })
        .collect();
    let mut actual_pairs = BTreeSet::new();
    for row in view.relations_raw() {
        let direction = view
            .relation_type_raw(&row.relation_type)
            .unwrap()
            .direction;
        for (left, right) in row.pairs() {
            let (left, right) = direction.pair(left, right);
            assert!(actual_pairs.insert((
                row.relation_type.to_string(),
                left.clone(),
                right.clone()
            )));
        }
    }
    assert_eq!(actual_pairs, expected_pairs);
    assert_eq!(
        view.assets().len(),
        expected.source_rows["project_asset"].len()
    );
    assert_eq!(
        view.memory().len(),
        expected.source_rows["agent_memory"].len()
    );
    // Writing days live beside the book document, in `stats:<book>`.
    let stats_id = format!("stats:{}", view.book_id());
    let writing_days = {
        let h = lib
            .open_doc(&stats_id, dr_store::OpenDoc::Existing)
            .unwrap();
        let book = view.book_id().clone();
        let days = h
            .read(move |d| {
                dr_doc::side::BorrowedStats::new(d, &book)
                    .unwrap()
                    .view()
                    .writing_days()
            })
            .unwrap();
        h.close();
        days
    };
    assert_eq!(
        writing_days.len(),
        expected.source_rows["writing_day"].len()
    );
    // `checkpoints:<book>`: its deterministic genesis, then one entry
    // checkpoint per 0.1 history row the import replayed (`m10-import.md`
    // 「历史快照」), each the twin of that row's history label.
    imported_checkpoints_match_the_history_labels(view, lib);
    // Level descriptions sit in the `说明` prose module (`in_book = false`),
    // never in a separate `/about` document.
    for tpl_id in [TPL_CATEGORY, TPL_STORYLINE, TPL_IDEA_GROUP, TPL_GROUP] {
        let tpl = view.template(&tid(tpl_id)).unwrap();
        let desc = tpl
            .modules
            .iter()
            .find(|m| m.id.as_str() == MOD_DESCRIPTION)
            .unwrap();
        assert_eq!(desc.name, "说明");
        assert!(!desc.config.in_book);
    }
    for entry in view.entries_raw() {
        assert!(
            lib.doc_info(&format!("body:{}/about", entry.id))
                .unwrap()
                .is_none(),
            "no /about prose doc for {}",
            entry.id
        );
    }
    let has_text_materials = expected.source_rows["library_item"]
        .iter()
        .any(|r| r["kind"].as_str() == Some("text"));
    let text_materials_root =
        has_text_materials.then(|| entry_id(view, &manifest::Entry::TextMaterials));
    let mut note_folders = BTreeSet::new();
    for row in &expected.source_rows["library_item"] {
        if row["kind"].as_str() != Some("text") {
            continue;
        }
        let mut cur = row["folder_id"].as_str();
        while let Some(fid) = cur {
            if !note_folders.insert(fid.to_string()) {
                break;
            }
            cur = expected.source_rows["material_folder"]
                .iter()
                .find(|f| f["id"].as_str() == Some(fid))
                .and_then(|f| f["parent_folder_id"].as_str());
        }
    }
    for row in &expected.source_rows["material_folder"] {
        let fid = row["id"].as_str().unwrap();
        if note_folders.contains(fid) {
            let actual = view.entry(&eid(fid)).unwrap();
            assert!(actual.is_level());
            assert_eq!(actual.title, row["name"].as_str().unwrap());
            let expected_parent = row["parent_folder_id"]
                .as_str()
                .filter(|p| note_folders.contains(*p))
                .map(eid)
                .or_else(|| text_materials_root.clone());
            assert_eq!(actual.parent, expected_parent);
        } else {
            assert!(view.entry(&eid(fid)).is_none());
        }
    }
    for row in &expected.source_rows["library_item"] {
        let mid_str = row["id"].as_str().unwrap();
        let kind = row["kind"].as_str().unwrap();
        if kind == "text" {
            let actual = view.entry(&eid(mid_str)).unwrap();
            assert!(!actual.is_level());
            assert_eq!(actual.title, row["title"].as_str().unwrap());
            let expected_parent = row["folder_id"]
                .as_str()
                .filter(|f| note_folders.contains(*f))
                .map(eid)
                .or_else(|| text_materials_root.clone());
            assert_eq!(actual.parent, expected_parent);
            let want_tpl = if row["task_todos"].as_i64() == Some(1) {
                tid(TPL_NOTE)
            } else {
                adapter::plain_note_template()
            };
            assert_eq!(actual.template, Some(want_tpl));
        } else {
            assert!(
                view.entry(&eid(mid_str)).is_none(),
                "non-text material {mid_str} goes into assets, not entries"
            );
        }
    }
    // The notes keep their 0.1 order (`order_key`, then id) among their
    // siblings (DY fix 9: the order assertion the material rows had).
    let mut notes_by_parent: BTreeMap<Option<EntryId>, Vec<(i64, String)>> = BTreeMap::new();
    for row in &expected.source_rows["library_item"] {
        if row["kind"].as_str() != Some("text") {
            continue;
        }
        let parent = row["folder_id"]
            .as_str()
            .filter(|f| note_folders.contains(*f))
            .map(eid)
            .or_else(|| text_materials_root.clone());
        notes_by_parent.entry(parent).or_default().push((
            row["order_key"].as_i64().unwrap_or(0),
            row["id"].as_str().unwrap().to_owned(),
        ));
    }
    let structure = view.structure_snapshot();
    for (parent, mut want) in notes_by_parent {
        want.sort();
        let want: Vec<String> = want.into_iter().map(|(_, id)| id).collect();
        let have: Vec<String> = structure
            .children_of(parent.as_ref())
            .into_iter()
            .map(|e| e.id.to_string())
            .filter(|id| want.contains(id))
            .collect();
        assert_eq!(have, want, "notes under {parent:?} keep their order");
    }
    for row in &expected.source_rows["project_asset"] {
        let actual = view
            .assets()
            .into_iter()
            .find(|a| a.id.as_str() == row["id"].as_str().unwrap())
            .unwrap();
        assert_eq!(actual.sha256, row["source_sha256"].as_str().unwrap());
        assert_eq!(actual.mime, row["source_mime"].as_str().unwrap());
        assert_eq!(actual.size, row["source_size_bytes"].as_i64().unwrap());
        assert_eq!(actual.width, row["width"].as_i64());
        assert_eq!(actual.height, row["height"].as_i64());
        let stored = lib
            .asset(actual.id.as_str(), dr_store::asset::Variant::Source)
            .unwrap()
            .unwrap();
        assert_eq!(stored.sha256, actual.sha256);
    }
    for row in &expected.source_rows["agent_memory"] {
        let actual = view
            .memory()
            .into_iter()
            .find(|m| m.id.as_str() == row["id"].as_str().unwrap())
            .unwrap();
        assert_eq!(actual.body, row["body"].as_str().unwrap());
        assert_eq!(actual.kind.as_str(), row["kind"].as_str().unwrap());
        assert_eq!(actual.source.as_str(), row["source"].as_str().unwrap());
        assert_eq!(actual.status.as_str(), row["status"].as_str().unwrap());
        assert_eq!(
            actual.target.as_ref().map(|t| t.kind.clone()),
            Some(EntityKind::Entry)
        );
        assert_eq!(
            actual.target.as_ref().map(|t| t.id.as_str()),
            row["target_id"].as_str()
        );
    }
    for row in &expected.source_rows["writing_day"] {
        assert!(
            writing_days
                .iter()
                .any(|d| d.device.as_str() == row["device_key"].as_str().unwrap()
                    && d.day.to_string() == row["day"].as_str().unwrap()
                    && d.words == row["words"].as_i64().unwrap())
        );
    }
    let story_template = view.template(&tid(TPL_STORYLINE)).unwrap();
    let initial = &story_template
        .modules
        .iter()
        .find(|m| m.id.as_str() == MOD_KV)
        .unwrap()
        .config
        .initial_kv;
    assert_eq!(
        initial
            .iter()
            .map(|f| (f.key.as_str(), f.value.as_str()))
            .collect::<Vec<_>>(),
        [("目标", "")]
    );
    let mut spans = std::collections::HashMap::new();
    for body in &expected.prose {
        if matches!(body.target, manifest::Body::Template(_)) {
            continue;
        }
        let lines = dr_import_v1::prose::pm::parse(body.json.as_deref().unwrap_or("{}")).unwrap();
        let blocks = dr_import_v1::prose::doc_blocks(&lines);
        for id in blocks.ranges.keys() {
            if let Some(s) = blocks.span(id) {
                spans.entry(id.clone()).or_insert(s);
            }
        }
    }
    let mut material_assets = std::collections::HashMap::new();
    let mut non_text_materials = std::collections::HashMap::new();
    // A material whose file row is gone has no file to embed or link to.
    let files: BTreeSet<&str> = expected.source_rows["project_asset"]
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    for row in &expected.source_rows["library_item"] {
        if let (Some(id), Some(aid)) = (row["id"].as_str(), row["asset_id"].as_str())
            && files.contains(aid)
            && let Ok(asset) = AssetId::parse(aid)
        {
            material_assets.insert(id.to_owned(), asset);
        }
        if row["kind"].as_str() != Some("text")
            && let (Some(id), Some(title)) = (row["id"].as_str(), row["title"].as_str())
        {
            non_text_materials.insert(id.to_owned(), title.to_owned());
        }
    }
    for body in &expected.prose {
        if matches!(body.target, manifest::Body::Template(_))
            && body
                .json
                .as_deref()
                .is_none_or(|j| !manifest::nonempty_body(j).unwrap())
        {
            continue;
        }
        let id = body_id(view, &body.target);
        let doc = load_prose(lib, &id);
        let json = body.json.as_deref().unwrap_or("{}");
        let lines = dr_import_v1::prose::pm::parse(json).unwrap();
        let blocks = dr_import_v1::prose::doc_blocks(&lines);
        let plan = dr_import_v1::prose::plan_v3(
            &lines,
            &blocks,
            &dr_import_v1::prose::Context {
                profile: ProseProfile::Prose,
                span: &|old| spans.get(old).cloned(),
                todo: &|id| Some(comment_id(id)),
                asset: &|id| material_assets.get(id).cloned(),
                non_text_material: &|id| non_text_materials.get(id).cloned(),
            },
        );
        assert_eq!(
            doc.view().plain_text().trim_end_matches('\n'),
            plan.body_text().trim_end_matches('\n'),
            "{id}"
        );
        let actual = dr_import_v1::prose::read::read_paras_v3(&doc.view());
        assert_eq!(actual.len(), plan.paras.len(), "{id}");
        for (actual, expected) in actual.iter().zip(plan.paras) {
            if expected.id.is_some() {
                assert_eq!(actual.id, expected.id, "{id}");
            }
            assert_eq!(actual.attrs, expected.attrs, "{id}");
            assert_eq!(actual.runs, expected.runs, "{id}");
            assert_eq!(actual.embed, expected.embed, "{id}");
            assert_eq!(actual.table_cells, expected.table_cells, "{id}");
            assert_eq!(actual.v3_links, expected.v3_links, "{id}");
        }
    }
}

#[test]
fn undecided_mapping_stops_before_target_or_device_writes() {
    // 1. Default MappingChoices now imports the complete v3 fixture cleanly
    //    (policies #22, #23, and #25 are all author-settled 11-11 defaults).
    let clean = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let clean_root = temp.path().join("library-default");
    let mut default_opts = options(&clean);
    default_opts.v3 = MappingChoices::default();
    let (outcome, _) = run::import(&clean.db, &clean_root, &default_opts).unwrap();
    assert!(matches!(outcome, Outcome::Imported(r) if r.books[0].status == "imported"));

    // 2. What still stops the import (a body cache that is not JSON; the
    //    other cases have defaults, `tests/defaults.rs`) stops before
    //    claiming device identity or creating library.sqlite.
    let old = fixture::build();
    {
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.execute(
            "UPDATE node_content SET content_json = '{broken' WHERE node_id = ?1",
            [CHAPTER],
        )
        .unwrap();
    }
    let root = temp.path().join("library");
    let device = temp.path().join("device");
    let mut options = options(&old);
    options.v3 = MappingChoices::default();
    options.device_dir = Some(device.clone());
    // The broken cache also breaks its handoff proof: past the gate.
    options.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let error = run::import(&old.db, &root, &options).unwrap_err();
    let dr_import_v1::ImportError::V3Pending(pending) = error else {
        panic!("{error}")
    };
    let codes: BTreeSet<_> = pending.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, BTreeSet::from(["unreadable-source-prose"]));
    assert!(!device.exists());
    // The copy it read goes too.
    assert!(!root.exists());
}

#[test]
fn every_inventory_row_imports_into_real_v3_documents_with_history() {
    let old = fixture::build();
    let expected = manifest::read(&old.db, BOOK).unwrap();
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("not imported")
    };
    assert_eq!(
        source_tree_snapshot(&old.root),
        before,
        "source bytes, sizes and mtimes must never change"
    );
    assert_eq!(receipt.books[0].status, "imported");
    assert_eq!(receipt.books[0].history_meta_checked, 3);
    assert_eq!(receipt.books[0].assets_copied, 1);
    assert!(
        receipt
            .docs
            .iter()
            .all(|d| d.stored_exactly && d.round_trips)
    );
    assert!(receipt.anchors.iter().all(|a| a.cursor));
    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    compare(&book.view(), &expected, &lib);
    assert!(lib.doc_info(&format!("node:{CHAPTER}")).unwrap().is_none());
    let chapter = load_prose(&lib, &adapter::body_id(CHAPTER, MOD_PROSE));
    let comment = book
        .view()
        .comments()
        .into_iter()
        .find(|c| c.id.as_str() == COMMENT)
        .unwrap();
    let resolved = chapter
        .view()
        .resolve(&dr_doc::Anchor::decode(comment.anchor.as_ref().unwrap()).unwrap())
        .unwrap();
    assert!(!resolved.range.is_empty());
    assert_eq!(comment.target_module, Some(mid(MOD_PROSE)));
    assert_eq!(lib.history(&chapter.doc_id().to_string()).unwrap().len(), 3);
    lib.close().unwrap();
    let (second, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(second,Outcome::Imported(r) if r.books[0].status == "already-imported"));
    assert_eq!(
        source_tree_snapshot(&old.root),
        before,
        "source bytes, sizes and mtimes must never change on repeat import"
    );
}

/// PT4 hand-back: a book imported from 0.1 is laid out from the built-in
/// 「写书」 and records it the way `project.create` does, by name too, so the
/// Agent's structure says where it came from.
#[test]
fn an_imported_book_names_the_built_in_template_as_its_source() {
    let old = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    let start = std::time::Instant::now();
    let ws = loop {
        match dr_workspace::Workspace::open_dir(&root, "k3-v3-test") {
            Ok(ws) => break ws,
            Err(error)
                if error.to_string().contains("already open") && start.elapsed().as_secs() < 5 =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(error) => panic!("{error}"),
        }
    };
    let project = ws
        .call(
            &dr_workspace::Actor::User,
            "project.get",
            serde_json::json!({"book": BOOK}),
        )
        .unwrap()["output"]
        .clone();
    assert_eq!(project["source"]["name"], "写书", "{project}");
    assert_eq!(project["source"]["origin"], "builtin", "{project}");
    let context =
        dr_agent_tools::StructureContext::for_book(&ws, &BookId::parse(BOOK).unwrap(), None)
            .unwrap()
            .unwrap();
    let text: serde_json::Value =
        serde_json::from_str(&context.to_contribution().unwrap().text).unwrap();
    assert_eq!(
        text["project_source"],
        serde_json::json!({"template": "写书"})
    );
    ws.close();
}

/// A book imported while the interface is in another language has the App's
/// own names in it, in every version of its history too, and the author's as
/// they were. They were simplified Chinese in every language.
#[test]
fn an_imported_book_has_the_apps_own_names_in_the_interface_language() {
    const STRAY: &str = "01900000-0000-7000-8000-0000000000e7";
    let same_name = fixture::build_associations(true);
    for (locale, old) in [("en", same_name), ("de", fixture::build())] {
        // The author has a relation under the very name the built-in one gets,
        // and an element is in no category.
        let c = rusqlite::Connection::open(&old.db).unwrap();
        let words = AdaptedNames::of(Some(locale));
        c.execute(
            "UPDATE entity_relation_type SET name = ?1, normalized_name = ?2
             WHERE id = ?3",
            [
                &words.association,
                &dr_model::shared::normalize_relation_type_name(&words.association),
                fixture::ASSOCIATION_AUTHOR_TYPE,
            ],
        )
        .unwrap();
        c.execute(
            "INSERT INTO element (id, project_id, category_id, name, summary, content_json, kv_json, aliases_json, created_at, updated_at)
             SELECT ?1, project_id, NULL, '无类的要素', '', '{}', '[]', '[]', created_at, updated_at FROM element WHERE id = ?2",
            [STRAY, ELEMENT],
        )
        .unwrap();
        drop(c);
        let temp = tempfile::tempdir().unwrap();
        let import = |name: &str, choices: MappingChoices| {
            let root = temp.path().join(name);
            let mut options = options(&old);
            options.v3 = choices;
            let (outcome, _) = run::import(&old.db, &root, &options).unwrap();
            let Outcome::Imported(receipt) = outcome else {
                panic!("not imported")
            };
            assert_eq!(receipt.books[0].status, "imported");
            assert!(
                !receipt.books[0]
                    .notes
                    .0
                    .contains_key("history-meta-differs")
            );
            open(&root)
        };
        let zh = import("zh", choices());
        let lib = import("other", choices().named_in(locale));
        let load = |lib: &Library| {
            let doc = lib.load_copy(&format!("book:{BOOK}")).unwrap();
            let bytes = doc.export(loro::ExportMode::Snapshot).unwrap();
            BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap()
        };
        let (zh_book, book) = (load(&zh), load(&lib));
        let view = book.view();
        adapter::validate(&view).unwrap();

        let novel = novel_project_template_in(&NovelRootEntries::new(), locale);
        // The App's own levels, and the titles of everything else.
        let titles = |view: &BookViewV3<'_>, novel: &ProjectTemplate, words: &AdaptedNames| {
            let roots = novel.entries.iter().filter(|e| e.parent.is_none());
            let own: BTreeSet<String> = roots
                .map(|e| e.title.clone())
                .chain([
                    words.text_materials.clone(),
                    words.unaffiliated.clone(),
                    words.uncategorized.clone(),
                ])
                .collect();
            let mut all: Vec<_> = view.entries_raw().into_iter().map(|e| e.title).collect();
            all.sort();
            for title in &own {
                let at = all.iter().position(|t| t == title);
                all.remove(at.unwrap_or_else(|| panic!("{locale}: no {title}")));
            }
            all
        };
        let zh_novel = novel_project_template();
        assert_eq!(
            titles(&view, &novel, &words),
            titles(&zh_book.view(), &zh_novel, &AdaptedNames::of(None)),
            "{locale}"
        );

        // The author's notes keep their tab, and the relation is one.
        let tabs = view.project().tabs;
        let tab = tabs
            .iter()
            .find(|t| t.id.as_str() == adapter::TEXT_MATERIALS_TAB);
        let TabMount::Entry { entry } = &tab.unwrap().mount else {
            panic!("the tab mounts an entry")
        };
        assert_eq!(view.entry(entry).unwrap().title, words.text_materials);
        let relations = view.relation_types_raw();
        let named = |name: &str| relations.iter().filter(|r| r.name == name).count();
        assert_eq!(named(&words.association), 1, "{locale}: {relations:?}");
        assert_eq!(named("关联"), 0);

        // The templates of the author's categories and storylines are copies
        // of the built-in ones.
        let says = |view: &BookViewV3<'_>, at: &str| {
            let project = view.project();
            assert_eq!(project.agent, novel.project.agent, "{at}");
            assert_eq!(project.source, novel.project.source, "{at}");
            assert_eq!(
                view.timeline_views_raw()[0].name,
                novel.views[0].name,
                "{at}"
            );
            let templates = view.templates();
            let built_in = |id: &str| {
                novel
                    .templates
                    .iter()
                    .find(|t| t.id.as_str() == id)
                    .unwrap()
            };
            for t in &templates {
                let from = match t.id.as_str() {
                    id if id.starts_with("import-category") => built_in(TPL_ELEMENT),
                    id if id.starts_with("import-storyline") => built_in(TPL_CHAPTER),
                    id if !novel.templates.iter().any(|n| n.id.as_str() == id) => {
                        built_in(TPL_NOTE)
                    }
                    id => built_in(id),
                };
                assert_eq!(t.agent, from.agent, "{at} {}", t.id);
                assert_eq!(t.verbs, from.verbs, "{at} {}", t.id);
                assert_eq!(t.modules.len(), from.modules.len(), "{at} {}", t.id);
                for (m, from) in t.modules.iter().zip(&from.modules) {
                    assert_eq!(
                        (&m.name, &m.agent),
                        (&from.name, &from.agent),
                        "{at} {}",
                        t.id
                    );
                    // Fields of the author's stand among them.
                    for def in &from.config.defs {
                        assert!(m.config.defs.contains(def), "{at} {} {def:?}", t.id);
                    }
                }
            }
            for id in [TPL_CHAPTER, TPL_IDEA, TPL_NOTE, TPL_STORYLINE, TPL_CATEGORY] {
                let t = templates.iter().find(|t| t.id.as_str() == id).unwrap();
                assert_eq!(t.name, built_in(id).name, "{at}");
            }
        };
        says(&view, locale);
        // What the history dialog reads a version's module names from.
        let mut versions = 0;
        for info in lib.docs(Some(BOOK), None).unwrap() {
            for label in lib.history(&info.doc_id).unwrap() {
                let Some(at) = &label.book_frontiers else {
                    continue;
                };
                let doc = lib.load_copy_at(&format!("book:{BOOK}"), at).unwrap();
                let id = BookId::parse(BOOK).unwrap();
                let old = dr_doc::v3::BorrowedBookV3::new(&doc, &id).unwrap();
                says(
                    &old.view(),
                    &format!("{locale} {} {}", info.doc_id, label.id),
                );
                versions += 1;
            }
        }
        assert!(versions > 2, "{versions}");

        // What the App writes about a picture the Agent made.
        let record = dr_import_v1::book::material_comment_id(
            &BookId::parse(BOOK).unwrap(),
            IMAGE,
            "provenance",
        );
        let body = view
            .comments()
            .into_iter()
            .find(|c| c.id == record)
            .unwrap()
            .body;
        let model = if locale == "en" {
            "Model: "
        } else {
            "Modell: "
        };
        assert!(body.text.starts_with(model), "{body:?}");
        zh.close().unwrap();
        lib.close().unwrap();
    }
}

/// The imported book's view binds the storylines level (2026-12-04 作者定：
/// 视图绑一个层级), so its lanes are the storylines living there and there is
/// no lane list of its own to repair: opening the imported library writes
/// nothing.
#[test]
fn an_imported_book_is_marked_and_writes_nothing_when_it_opens() {
    let old = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    let lib = open(&root);
    let doc = lib.load_copy(&format!("book:{BOOK}")).unwrap();
    let id = BookId::parse(BOOK).unwrap();
    let book = dr_doc::v3::BorrowedBookV3::new(&doc, &id).unwrap();
    let view = book.view();
    let views = view.timeline_views_raw();
    assert!(!views.is_empty());
    for tv in &views {
        assert!(tv.level.is_some(), "the view binds a level");
        assert!(!view.timeline_view_lanes(tv).is_empty());
    }
    assert!(!view.needs_repair());
    lib.close().unwrap();
    assert_eq!(dr_testkit::seed::writes_on_open(&root), Ok(0));
}

#[test]
fn an_element_whose_category_has_no_row_goes_under_uncategorized_and_is_recorded() {
    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();
    c.execute(
        "UPDATE element SET category_id='missing' WHERE id=?1",
        [ELEMENT],
    )
    .unwrap();
    drop(c);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("not imported")
    };
    assert!(receipt.books[0].adjustments.iter().any(|a| {
        a.code == "element-missing-category"
            && a.id == ELEMENT
            && a.original.as_deref() == Some("\"missing\"")
    }));
    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let element = book.view().entry(&eid(ELEMENT)).unwrap();
    let mut home = book.view().entry(element.parent.as_ref().unwrap()).unwrap();
    if home.title != "未分类" {
        home = book.view().entry(home.parent.as_ref().unwrap()).unwrap();
    }
    assert_eq!(home.title, "未分类");
    lib.close().unwrap();
}

#[test]
fn catalog_already_stored_before_interruption_keeps_its_generated_roots_on_resume() {
    let old = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let opts = options(&old);
    let cancel = opts.cancel.clone();
    let (first, _) = run::import_with(&old.db, &root, &opts, &mut |p| {
        if p.step == dr_import_v1::progress::Step::Assets && p.done == 0 {
            cancel.now();
        }
    })
    .unwrap();
    assert!(matches!(first, Outcome::Imported(r) if r.books[0].status == "importing"));
    let load = |lib: &Library| {
        let bytes = lib
            .load_copy(&format!("book:{BOOK}"))
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap();
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap()
    };
    let roots = |book: &BookDocV3| -> Vec<EntryId> {
        let mut out: Vec<EntryId> = [TPL_MANUSCRIPT, TPL_IDEAS, TPL_ELEMENTS, TPL_STORYLINES]
            .iter()
            .map(|tpl| book.view().root_entry_by_template(&tid(tpl)).unwrap().id)
            .collect();
        if let Some(tm) = book.view().entries_raw().into_iter().find(|e| {
            e.parent.is_none() && e.template == Some(tid(TPL_GROUP)) && e.title == "文本素材"
        }) {
            out.push(tm.id);
        }
        out
    };
    let lib = open(&root);
    let before = load(&lib);
    let expected = manifest::read(&old.db, BOOK).unwrap();
    adapter::validate(&before.view()).unwrap();
    lib.close().unwrap();
    let (second, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(second, Outcome::Imported(r) if r.books[0].status == "imported"));
    let lib = open(&root);
    let after = load(&lib);
    assert_eq!(roots(&before), roots(&after));
    assert_eq!(
        before.view().timeline_views_raw()[0].id,
        after.view().timeline_views_raw()[0].id
    );
    compare(&after.view(), &expected, &lib);
    let chapter = adapter::body_id(CHAPTER, MOD_PROSE);
    assert_eq!(lib.history(&chapter.to_string()).unwrap().len(), 3);
    lib.close().unwrap();
}

#[test]
fn imported_associations_keep_chronological_rows_and_survive_resume() {
    assert_imported_associations(false);
}

#[test]
fn imported_associations_reuse_the_authors_normalized_name_and_direction() {
    assert_imported_associations(true);
}

fn assert_imported_associations(same_name: bool) {
    use fixture::{
        ASSOCIATION_AUTHOR_TYPE, ASSOCIATION_FIRST, ASSOCIATION_NOTE_CHAPTER,
        ASSOCIATION_NOTE_ELEMENT, ASSOCIATION_SECOND, ASSOCIATION_SECOND_TIME, ASSOCIATION_THIRD,
    };

    let old = fixture::build_associations(same_name);
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let opts = options(&old);
    let load = |lib: &Library| {
        let bytes = lib
            .load_copy(&format!("book:{BOOK}"))
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap();
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap()
    };
    let association = |book: &BookDocV3| {
        let view = book.view();
        let types = view.relation_types_raw();
        let matches: Vec<_> = types
            .iter()
            .filter(|ty| ty.normalized_name == "关联")
            .collect();
        assert_eq!(matches.len(), 1);
        let ty = matches[0];
        let rows: Vec<_> = view
            .relations_raw()
            .into_iter()
            .filter(|row| row.relation_type == ty.id)
            .collect();
        (ty.clone(), rows)
    };

    let cancel = opts.cancel.clone();
    let (first, _) = run::import_with(&old.db, &root, &opts, &mut |p| {
        if p.step == dr_import_v1::progress::Step::Assets && p.done == 0 {
            cancel.now();
        }
    })
    .unwrap();
    assert!(matches!(first, Outcome::Imported(r) if r.books[0].status == "importing"));
    let lib = open(&root);
    let interrupted = association(&load(&lib));
    lib.close().unwrap();
    assert_eq!(source_tree_snapshot(&old.root), before);

    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected resumed import")
    };
    let record = receipt
        .books
        .iter()
        .find(|rec| rec.book_id == BOOK)
        .unwrap();
    assert_eq!(record.status, "imported");
    assert_eq!(
        record.notes.0.get("built-in-relation-type-dropped"),
        Some(&1)
    );
    assert_eq!(record.notes.0.get("relation-todo-end-dropped"), Some(&1));
    assert_eq!(record.notes.0.get("relation-patch-end-dropped"), Some(&1));
    assert!(
        !record
            .notes
            .0
            .contains_key("relation-built-in-entries-dropped")
    );
    let summary = std::fs::read_to_string(root.join("import-v1/summary.md")).unwrap();
    assert!(!summary.contains("两头都是条目的关系没有导入"));

    let lib = open(&root);
    let book = load(&lib);
    let (ty, rows) = association(&book);
    assert_eq!((ty.clone(), rows.clone()), interrupted);
    assert_eq!(ty.name, "关联");
    let generic = format!("system:generic-association:{BOOK}");
    let original_type = if same_name {
        "legacy-association-by-key"
    } else {
        &generic
    };
    for id in [&generic[..], original_type] {
        assert!(
            book.view()
                .relation_type_raw(&RelationTypeId::parse(id).unwrap())
                .is_none()
        );
    }
    let chapter_row = if same_name {
        assert_eq!(ty.id.as_str(), ASSOCIATION_AUTHOR_TYPE);
        assert_eq!(ty.direction, RelationDirection::Symmetric);
        assert_eq!(ty.description, LinkedText::plain("作者写的描述"));
        "rel-association-authored"
    } else {
        assert_eq!(ty.direction, RelationDirection::Directed);
        assert_eq!(ty.description, LinkedText::default());
        ASSOCIATION_FIRST
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().flat_map(|row| row.pairs()).count(), 3);
    let row = |id: &str| rows.iter().find(|row| row.id.as_str() == id).unwrap();
    assert_eq!(
        row(chapter_row).left,
        BTreeSet::from([eid(NOTE), eid(ASSOCIATION_NOTE_CHAPTER)])
    );
    assert_eq!(row(chapter_row).right, BTreeSet::from([eid(CHAPTER)]));
    assert_eq!(
        row(ASSOCIATION_THIRD).left,
        BTreeSet::from([eid(ASSOCIATION_NOTE_ELEMENT)])
    );
    assert_eq!(
        row(ASSOCIATION_THIRD).right,
        BTreeSet::from([eid(fixture::ELEMENT_OTHER)])
    );
    let originals: BTreeMap<_, _> = lib
        .local_read(|c| {
            let mut query = c.prepare(
                "SELECT id, json FROM import_original
                 WHERE collection='relations' AND field='source-association'
                   AND run_id = (SELECT max(run_id) FROM import_book WHERE book_id=?1 AND status='imported')",
            )?;
            Ok(query
                .query_map([BOOK], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(originals.len(), 3);
    for (id, from, kind, to, created_at) in [
        (ASSOCIATION_FIRST, NOTE, "node", CHAPTER, T0),
        (
            ASSOCIATION_SECOND,
            ASSOCIATION_NOTE_CHAPTER,
            "node",
            CHAPTER,
            ASSOCIATION_SECOND_TIME,
        ),
        (
            ASSOCIATION_THIRD,
            ASSOCIATION_NOTE_ELEMENT,
            "element",
            fixture::ELEMENT_OTHER,
            T1,
        ),
    ] {
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&originals[id]).unwrap(),
            serde_json::json!({
                "relationType":original_type, "from":{"kind":"library_item","id":from},
                "to":{"kind":kind,"id":to}, "createdAt":created_at,
            }),
        );
    }
    lib.close().unwrap();
    let (repeat, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(repeat, Outcome::Imported(r) if r.books[0].status == "already-imported"));
    let lib = open(&root);
    assert_eq!(load(&lib).version(), book.version());
    lib.close().unwrap();
    assert_eq!(source_tree_snapshot(&old.root), before);
}

#[test]
fn broken_built_in_associations_stay_in_the_receipt_without_blocking_import() {
    use serde_json::json;

    let old = fixture::build();
    let generic = format!("system:generic-association:{BOOK}");
    let broken = [
        (
            "rel-missing-note",
            "library_item",
            "old-note",
            CHAPTER,
            "relation-missing-entry-dropped",
        ),
        (
            "rel-missing-chapter",
            "library_item",
            NOTE,
            "old-chapter",
            "relation-missing-entry-dropped",
        ),
        (
            "rel-self",
            "node",
            CHAPTER,
            CHAPTER,
            "relation-self-end-dropped",
        ),
    ];
    let conn = rusqlite::Connection::open(&old.db).unwrap();
    for (relation, from_kind, from, to, _) in broken {
        conn.execute(
            "INSERT INTO entity_relation (id, project_id, from_kind, from_id, to_kind, to_id, relation_type_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'node', ?5, ?6, ?7, ?7)",
            rusqlite::params![relation, BOOK, from_kind, from, to, generic, T0],
        )
        .unwrap();
    }
    drop(conn);
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported")
    };
    let record = &receipt.books[0];
    assert_eq!(record.status, "imported");
    assert_eq!(
        record.notes.0.get("relation-missing-entry-dropped"),
        Some(&2)
    );
    assert_eq!(record.notes.0.get("relation-self-end-dropped"), Some(&1));
    for (relation, from_kind, from, to, reason) in broken {
        let (_, _, _, raw) = receipt
            .originals
            .iter()
            .find(|(collection, id, field, _)| {
                collection == "relations" && id == relation && field == "dropped"
            })
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(raw).unwrap(),
            json!({
                "reason":reason, "relationType":generic, "from":{"kind":from_kind,"id":from},
                "to":{"kind":"node","id":to}, "createdAt":T0,
            })
        );
    }
    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    let rows = view.relations_raw();
    assert_eq!(rows.len(), 2);
    let row = rows
        .iter()
        .find(|row| view.relation_type_raw(&row.relation_type).unwrap().name == "关联")
        .unwrap();
    assert_eq!(row.left, BTreeSet::from([eid(NOTE)]));
    assert_eq!(row.right, BTreeSet::from([eid(CHAPTER)]));
    lib.close().unwrap();
    assert_eq!(source_tree_snapshot(&old.root), before);
}

#[test]
fn interrupted_v3_import_resumes_with_the_same_policy_and_rejects_another_path() {
    let old = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let opts = options(&old);
    let cancel = opts.cancel.clone();
    let (first, _) = run::import_with(&old.db, &root, &opts, &mut |p| {
        if p.step == dr_import_v1::progress::Step::Bodies && p.done == 1 {
            cancel.now();
        }
    })
    .unwrap();
    assert!(matches!(first,Outcome::Imported(r) if r.books[0].status == "importing"));
    let lib = open(&root);
    assert!(lib.doc_info(&format!("book:{BOOK}")).unwrap().is_none());
    lib.close().unwrap();
    let mut changed = options(&old);
    changed.v3.profile = Some("different test policy".into());
    assert!(
        matches!(run::import(&old.db,&root,&changed),Err(dr_import_v1::ImportError::Invalid(message)) if message.contains("mapping policy"))
    );
    let lib = open(&root);
    lib.close().unwrap();
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("resume")
    };
    assert_eq!(receipt.books[0].status, "imported");
    let lib = open(&root);
    let copy = lib.load_copy(&format!("book:{BOOK}")).unwrap();
    let book = BookDocV3::load(
        BookId::parse(BOOK).unwrap(),
        random_device_peer(),
        &[copy.export(loro::ExportMode::Snapshot).unwrap()],
    )
    .unwrap();
    compare(&book.view(), &manifest::read(&old.db, BOOK).unwrap(), &lib);
    let chapter = adapter::body_id(CHAPTER, MOD_PROSE);
    assert_eq!(lib.history(&chapter.to_string()).unwrap().len(), 3);
    lib.close().unwrap();
}

#[test]
fn historical_kv_and_custom_fields_can_share_the_builtin_summarys_display_name() {
    use serde_json::json;
    for storyline in [false, true] {
        let old = fixture::build();
        let c = rusqlite::Connection::open(&old.db).unwrap();
        let (kind, id, metadata) = if storyline {
            c.execute("UPDATE entity_kv_entry SET key='摘要' WHERE id='kv-4'", [])
                .unwrap();
            c.execute(
                "UPDATE storylines SET kv_json=replace(kv_json,'起点','摘要') WHERE id=?1",
                [STORYLINE],
            )
            .unwrap();
            (
                "storyline",
                STORYLINE,
                json!({"name":"主线","summary":"主人公","kvJson":json!([{"key":"摘要","value":"未庄"}]).to_string()}),
            )
        } else {
            c.execute(
                "UPDATE entity_kv_entry SET key='摘要' WHERE id IN ('kv-7','kv-8')",
                [],
            )
            .unwrap();
            c.execute("UPDATE element_category SET element_template_kv_json=replace(element_template_kv_json,'年龄','摘要') WHERE id=?1",[CATEGORY]).unwrap();
            c.execute(
                "UPDATE element SET kv_json=replace(kv_json,'年龄','摘要') WHERE id=?1",
                [ELEMENT],
            )
            .unwrap();
            let mut metadata: serde_json::Value = serde_json::from_str(ELEMENT_META_V1).unwrap();
            metadata["kvJson"] = json!(
                json!([{"key":"摘要","value":"30"},{"key":"职业","value":"短工"}]).to_string()
            );
            ("element", ELEMENT, metadata)
        };
        c.execute("UPDATE entity_snapshot_history SET entity_kind=?1,entity_id=?2,meta_json=?3 WHERE id='h-3'",rusqlite::params![kind,id,metadata.to_string()]).unwrap();
        drop(c);
        let temp = tempfile::tempdir().unwrap();
        let (outcome, _) =
            run::import(&old.db, &temp.path().join("library"), &options(&old)).unwrap();
        let Outcome::Imported(receipt) = outcome else {
            panic!("import")
        };
        assert_eq!(receipt.books[0].history_meta_checked, 3);
        assert!(
            !receipt.books[0]
                .notes
                .0
                .contains_key("history-meta-differs")
        );
    }
}

#[test]
fn the_development_cli_exposes_v3_preflight_and_imports_default_acts() {
    let blocked = fixture::build();
    let c = rusqlite::Connection::open(&blocked.db).unwrap();
    c.execute(
        "UPDATE node_content SET content_json = '{broken' WHERE node_id = ?1",
        rusqlite::params![CHAPTER],
    )
    .unwrap();
    drop(c);
    let temp = tempfile::tempdir().unwrap();
    let blocked_root = temp.path().join("blocked");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_m10-import"))
        .args(["import"])
        .arg(&blocked.db)
        .arg("--to")
        .arg(&blocked_root)
        // The broken cache also breaks its handoff proof; the gate is not
        // what this checks.
        .args(["--v3", "--no-index", "--accept"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["outcome"], "v3-pending");
    assert!(
        value["pending"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "unreadable-source-prose")
    );
    assert!(!blocked_root.join("library.sqlite").exists());

    let old = fixture::build();
    let root = temp.path().join("library");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_m10-import"))
        .args(["import"])
        .arg(&old.db)
        .arg("--to")
        .arg(&root)
        .args(["--v3", "--no-index"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["outcome"], "imported");
    assert!(root.join("library.sqlite").exists());
}

fn source_tree_snapshot(
    root: &std::path::Path,
) -> Vec<(String, u64, std::time::SystemTime, String)> {
    fn walk(
        base: &std::path::Path,
        dir: &std::path::Path,
        out: &mut Vec<(String, u64, std::time::SystemTime, String)>,
    ) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = std::fs::read(&path).unwrap();
                out.push((
                    rel,
                    meta.len(),
                    meta.modified().unwrap(),
                    sha256_bytes(&bytes),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn legacy_entity_links_adapt_losslessly_to_v3_across_bodies_templates_and_history() {
    use serde_json::json;

    let old = fixture::build();
    let rich_element_v1 = json!({
        "type": "doc",
        "content": [{
            "type": "paragraph",
            "attrs": {"id": "e-p1"},
            "content": [
                {"type": "text", "text": "旧版参考"},
                {
                    "type": "text",
                    "text": "札记",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": NOTE}}]
                }
            ]
        }]
    });
    let rich_element_live = json!({
        "type": "doc",
        "content": [{
            "type": "paragraph",
            "attrs": {"id": "e-p1"},
            "content": [
                {
                    "type": "text",
                    "text": "札记",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": NOTE}}]
                },
                {"type": "text", "text": "与"},
                {
                    "type": "text",
                    "text": "引文整段",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "node", "targetId": CHAPTER, "targetBlockId": "q", "targetEndBlockId": "q"}}]
                },
                {"type": "text", "text": "及"},
                {
                    "type": "text",
                    "text": "主线简介",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "storyline", "targetId": STORYLINE, "targetBlockId": "s-p1"}}]
                },
                {"type": "text", "text": "和"},
                {
                    "type": "text",
                    "text": "分类简介",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "category", "targetId": CATEGORY, "module": MOD_DESCRIPTION}}]
                }
            ]
        }]
    });
    let rich_category_tpl = json!({
        "type": "doc",
        "content": [{
            "type": "paragraph",
            "attrs": {"id": "tpl-p1"},
            "content": [
                {
                    "type": "text",
                    "text": "模板参考札记",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "material", "targetId": NOTE}}]
                },
                {"type": "text", "text": "："},
                {
                    "type": "text",
                    "text": "第一章首段",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "node", "targetId": CHAPTER, "targetModule": MOD_PROSE, "targetBlockId": "p1"}}]
                }
            ]
        }]
    });

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE entity_snapshot_history SET content_json=?1 WHERE id='h-3'",
        [rich_element_v1.to_string()],
    )
    .unwrap();
    c.execute(
        "UPDATE element SET content_json=?1 WHERE id=?2",
        rusqlite::params![rich_element_live.to_string(), ELEMENT],
    )
    .unwrap();
    c.execute(
        "UPDATE element_category SET element_template_json=?1 WHERE id=?2",
        rusqlite::params![rich_category_tpl.to_string(), CATEGORY],
    )
    .unwrap();
    drop(c);

    let before = source_tree_snapshot(&old.root);
    assert!(before.len() >= 3);
    let expected = manifest::read(&old.db, BOOK).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported")
    };
    assert_eq!(before, source_tree_snapshot(&old.root));
    assert!(
        receipt
            .docs
            .iter()
            .all(|d| d.stored_exactly && d.round_trips)
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    compare(&book.view(), &expected, &lib);

    // A link to a note, a storyline or a category was picked in 0.1: it is
    // recorded as manual (`kernel-v5.md` §16 「从 0.1 导入」).
    let elem_doc_id = adapter::body_id(ELEMENT, MOD_PROSE);
    let elem_doc = load_prose(&lib, &elem_doc_id);
    assert_eq!(
        elem_doc.view().entity_links_v3(),
        vec![
            (
                0..2,
                EntityLinkV3 {
                    target: NOTE.into(),
                    kind: EntityKind::Entry,
                    module: None,
                    block: None,
                    end_block: None,
                    manual: true,
                }
            ),
            (
                3..7,
                EntityLinkV3 {
                    target: CHAPTER.into(),
                    kind: EntityKind::Entry,
                    module: Some(mid(MOD_PROSE)),
                    block: Some(BlockId::parse("q1").unwrap()),
                    end_block: Some(BlockId::parse("q2").unwrap()),
                    manual: false,
                }
            ),
            (
                8..12,
                EntityLinkV3 {
                    target: STORYLINE.into(),
                    kind: EntityKind::Entry,
                    module: Some(mid(MOD_DESCRIPTION)),
                    block: Some(BlockId::parse("s-p1").unwrap()),
                    end_block: None,
                    manual: true,
                }
            ),
            (
                13..17,
                EntityLinkV3 {
                    target: CATEGORY.into(),
                    kind: EntityKind::Entry,
                    module: Some(mid(MOD_DESCRIPTION)),
                    block: None,
                    end_block: None,
                    manual: true,
                }
            ),
        ]
    );

    // Historical frontier of element body preserves the v1 material link!
    let elem_hist = lib.history(&elem_doc_id.to_string()).unwrap();
    let v1_label = elem_hist.iter().find(|h| h.label == "periodic").unwrap();
    let elem_bytes = vec![
        lib.load_copy(&elem_doc_id.to_string())
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap(),
    ];
    let elem_at_v1 =
        dr_doc::prose::ProseReader::load_at(elem_doc_id, &elem_bytes, &v1_label.frontiers).unwrap();
    assert_eq!(
        elem_at_v1.view().entity_links_v3(),
        vec![(
            4..6,
            EntityLinkV3 {
                target: NOTE.into(),
                kind: EntityKind::Entry,
                module: None,
                block: None,
                end_block: None,
                manual: true,
            }
        )]
    );

    // Category prose template preserves both material and explicit-module block links!
    let tpl_doc_id = DocId::Template(TemplateId::for_entry_module(
        book.view().book_id(),
        &adapter::category_template(CATEGORY),
        &mid(MOD_PROSE),
    ));
    let tpl_doc = load_prose(&lib, &tpl_doc_id);
    assert_eq!(
        tpl_doc.view().entity_links_v3(),
        vec![
            (
                0..6,
                EntityLinkV3 {
                    target: NOTE.into(),
                    kind: EntityKind::Entry,
                    module: None,
                    block: None,
                    end_block: None,
                    manual: true,
                }
            ),
            (
                7..12,
                EntityLinkV3 {
                    target: CHAPTER.into(),
                    kind: EntityKind::Entry,
                    module: Some(mid(MOD_PROSE)),
                    block: Some(BlockId::parse("p1").unwrap()),
                    end_block: None,
                    manual: false,
                }
            ),
        ]
    );
    lib.close().unwrap();
}

/// `kernel-v5.md` §16 「从 0.1 导入」: what 0.1 linked by itself (every
/// element, chapter and idea) comes in with its 「自动链接」 on, everything
/// else off. A link 0.1 drew to an element, a chapter or an idea is
/// automatic, as 0.1 made it; one to a text material's note, a storyline or
/// a category could only have been picked by the author, so it comes in
/// recorded as picked and shows as it did, the switch off — in the prose, a
/// table cell or a TODO projected from a line.
#[test]
fn imported_entries_keep_linking_as_0_1_linked_them() {
    use serde_json::json;

    let link = |text: &str, kind: &str, id: &str| {
        json!({"type": "text", "text": text,
            "marks": [{"type": "entityLink", "attrs": {"targetKind": kind, "targetId": id}}]})
    };
    let old = fixture::build();
    let live = json!({
        "type": "doc",
        "content": [{
            "type": "paragraph",
            "attrs": {"id": "e-p1"},
            "content": [
                link("札记", "library_item", NOTE),
                {"type": "text", "text": "与"},
                link("第一章", "node", CHAPTER),
                {"type": "text", "text": "及"},
                link("主线", "storyline", STORYLINE),
                {"type": "text", "text": "和"},
                link("分类", "category", CATEGORY),
                {"type": "text", "text": "、"},
                link("构想", "node", IDEA)
            ]
        }, {
            "type": "table",
            "attrs": {"id": "e-t"},
            "content": [{"type": "tableRow", "content": [
                {"type": "tableCell", "content": [{"type": "paragraph", "content": [link("主线", "storyline", STORYLINE)]}]},
                {"type": "tableCell", "content": [{"type": "paragraph", "content": [link("第一章", "node", CHAPTER)]}]}
            ]}]
        }]
    });
    // The note's checklist item, a TODO in 0.1: its comment follows the line.
    let note = json!({
        "type": "doc",
        "content": [{"type": "taskList", "attrs": {"id": "tl"}, "content": [{
            "type": "taskItem",
            "attrs": {"id": "ti1", "checked": false, "todoId": NOTE_TODO},
            "content": [{"type": "paragraph", "attrs": {"id": "tp1"}, "content": [
                {"type": "text", "text": "核对"},
                link("主线", "storyline", STORYLINE),
                {"type": "text", "text": "里的称呼"}
            ]}]
        }]}]
    });
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE element SET content_json=?1 WHERE id=?2",
        rusqlite::params![live.to_string(), ELEMENT],
    )
    .unwrap();
    c.execute(
        "UPDATE library_item SET body_json=?1 WHERE id=?2",
        rusqlite::params![note.to_string(), NOTE],
    )
    .unwrap();
    drop(c);
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    // The source's bytes and times are left as they were.
    assert_eq!(before, source_tree_snapshot(&old.root));

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    let switch = |id: &str| view.entry_raw(&eid(id)).unwrap().auto_link;
    for id in [ELEMENT, CHAPTER, IDEA] {
        assert!(switch(id), "{id} linked by itself in 0.1");
    }
    for id in [NOTE, STORYLINE, CATEGORY] {
        assert!(!switch(id), "{id} was not linked by itself in 0.1");
    }
    // Every entry of another kind is off: the roots, groups and the rest.
    for e in view.entries_raw() {
        let linked_kind = e.template.as_ref().is_some_and(|t| {
            [TPL_CHAPTER, TPL_IDEA, TPL_ELEMENT].contains(&t.as_str())
                || t.as_str().starts_with("import-category-")
        });
        if !linked_kind {
            assert!(!e.auto_link, "{} ({:?})", e.title, e.template);
        }
    }
    // The links: automatic to what 0.1 linked by itself, picked to the
    // rest; every one shows as 0.1 showed it, the setting on or off for the
    // picked ones.
    let states = LinkEntries::of(view.graph().entries.values());
    let picked = |id: &str| [NOTE, STORYLINE, CATEGORY].contains(&id);
    let check = |links: Vec<(String, bool)>| {
        for (target, manual) in &links {
            assert_eq!(*manual, picked(target), "{target}");
            assert_eq!(
                states.show(target, *manual, true),
                LinkShow::Live,
                "{target}"
            );
            if *manual {
                assert_eq!(states.show(target, *manual, false), LinkShow::Live);
            }
        }
        links.into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    let doc = load_prose(&lib, &adapter::body_id(ELEMENT, MOD_PROSE));
    let prose: Vec<(String, bool)> = doc
        .view()
        .entity_links_v3()
        .into_iter()
        .map(|(_, l)| (l.target, l.manual))
        .collect();
    assert_eq!(
        check(prose),
        [NOTE, CHAPTER, STORYLINE, CATEGORY, IDEA].map(str::to_owned)
    );
    // The table's cells.
    let view_doc = doc.view();
    let (embed, rows, cols) = view_doc
        .paragraphs()
        .find_map(|p| match view_doc.embed(p.embed()?)? {
            dr_doc::prose::EmbedView::Table { id, rows, cols, .. } => Some((id, rows, cols)),
            _ => None,
        })
        .expect("the element's table");
    let mut cells = Vec::new();
    for r in &rows {
        for c in &cols {
            for (_, l) in view_doc
                .table_cell_entity_links_v3(&embed, &r.id, &c.id)
                .unwrap_or_default()
            {
                cells.push((l.target, l.manual));
            }
        }
    }
    assert_eq!(check(cells), [STORYLINE, CHAPTER].map(str::to_owned));
    // The TODO projected from the note's line.
    let todo = view
        .comments()
        .into_iter()
        .find(|c| c.body.text.contains("里的称呼"))
        .expect("the note's TODO");
    assert_eq!(
        check(
            todo.body
                .links
                .iter()
                .map(|l| (l.entry.to_string(), l.manual))
                .collect()
        ),
        [STORYLINE.to_owned()]
    );
    lib.close().unwrap();
}

#[test]
fn non_empty_field_defaults_import_losslessly_in_live_and_historical_catalogs() {
    use serde_json::json;

    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE entity_kv_entry SET value='二十五' WHERE id='kv-7'",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO entity_kv_entry (id, project_id, owner_kind, owner_id, namespace, key, value) VALUES ('kv-cat-job', ?1, 'element-category', ?2, 'element-template', '职业', '游民')",
        rusqlite::params![BOOK, CATEGORY],
    )
    .unwrap();
    c.execute(
        "UPDATE element_category SET element_template_kv_json=?1 WHERE id=?2",
        rusqlite::params![
            json!([
                {"key": "年龄", "value": "二十五"},
                {"key": "职业", "value": "游民"}
            ])
            .to_string(),
            CATEGORY
        ],
    )
    .unwrap();
    // Replay a historical snapshot on CATEGORY where default values were earlier ("二十" / "").
    let hist_meta = json!({
        "name": "人物",
        "elementTemplateKvJson": json!([
            {"key": "年龄", "value": "二十"},
            {"key": "职业", "value": ""}
        ]).to_string()
    });
    c.execute(
        "INSERT INTO entity_snapshot_history (id, project_id, entity_kind, entity_id, state_blob, content_json, meta_json, created_at) VALUES ('h-cat-1', ?1, 'category', ?2, X'00', ?3, ?4, '2026-09-30T08:00:00.000Z')",
        rusqlite::params![BOOK, CATEGORY, STORYLINE_JSON, hist_meta.to_string()],
    )
    .unwrap();
    drop(c);

    let before = source_tree_snapshot(&old.root);
    let expected = manifest::read(&old.db, BOOK).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported")
    };
    assert_eq!(before, source_tree_snapshot(&old.root));
    assert_eq!(receipt.books[0].history_meta_checked, 4);
    assert!(
        !receipt.books[0]
            .notes
            .0
            .contains_key("history-meta-differs")
    );

    let lib = open(&root);
    let book_copy = lib.load_copy(&format!("book:{BOOK}")).unwrap();
    let book_bytes = book_copy.export(loro::ExportMode::Snapshot).unwrap();
    let book = BookDocV3::load(
        BookId::parse(BOOK).unwrap(),
        random_device_peer(),
        std::slice::from_ref(&book_bytes),
    )
    .unwrap();
    compare(&book.view(), &expected, &lib);

    // Live template definitions carry the imported default values.
    let live_tpl = book
        .view()
        .template(&adapter::category_template(CATEGORY))
        .unwrap();
    let live_defs: std::collections::BTreeMap<_, _> = live_tpl
        .modules
        .iter()
        .flat_map(|m| &m.config.defs)
        .map(|d| (d.name.as_str(), d.default_value.clone()))
        .collect();
    assert_eq!(
        live_defs.get("年龄").cloned().flatten(),
        Some(FieldValue::Text("二十五".into()))
    );
    assert_eq!(
        live_defs.get("职业").cloned().flatten(),
        Some(FieldValue::Text("游民".into()))
    );

    // Existing imported elements retain their own authored values rather than template defaults.
    let elem = book.view().entry(&eid(ELEMENT)).unwrap();
    assert_eq!(text(&elem, "kv-7").as_deref(), Some("35"));
    assert_eq!(text(&elem, "kv-cat-job").as_deref(), Some("短工"));

    // Historical book frontier at h-cat-1 carries the historical default ("二十" and None)!
    let cat_doc_id = adapter::body_id(CATEGORY, MOD_DESCRIPTION);
    let cat_hist = lib.history(&cat_doc_id.to_string()).unwrap();
    let cat_label = cat_hist.iter().find(|h| h.label == "periodic").unwrap();
    let detached = dr_doc::v3::BookReaderV3::load_at(
        BookId::parse(BOOK).unwrap(),
        std::slice::from_ref(&book_bytes),
        cat_label
            .book_frontiers
            .as_ref()
            .expect("labels carry the book's version"),
    )
    .unwrap();
    let hist_tpl = detached
        .view()
        .template(&adapter::category_template(CATEGORY))
        .unwrap();
    let hist_defs: std::collections::BTreeMap<_, _> = hist_tpl
        .modules
        .iter()
        .flat_map(|m| &m.config.defs)
        .map(|d| (d.name.as_str(), d.default_value.clone()))
        .collect();
    assert_eq!(
        hist_defs.get("年龄").cloned().flatten(),
        Some(FieldValue::Text("二十".into()))
    );
    assert_eq!(hist_defs.get("职业").cloned().flatten(), None);
    lib.close().unwrap();
}

#[test]
fn marked_and_linked_legacy_table_cells_import_losslessly_across_profiles_templates_and_history() {
    use dr_model::prose::LINE_BREAK;
    use serde_json::json;

    let old = fixture::build();
    let elem_table_v1 = json!({
        "type": "doc",
        "content": [{
            "type": "table",
            "attrs": {"id": "tbl-elem"},
            "content": [{
                "type": "tableRow",
                "content": [
                    {
                        "type": "tableCell",
                        "content": [{
                            "type": "paragraph",
                            "content": [{
                                "type": "text",
                                "text": "旧格",
                                "marks": [{"type": "italic"}]
                            }]
                        }]
                    },
                    {
                        "type": "tableCell",
                        "content": [{
                            "type": "paragraph",
                            "content": [{"type": "text", "text": "将删列"}]
                        }]
                    }
                ]
            }]
        }]
    });
    let elem_table_live = json!({
        "type": "doc",
        "content": [{
            "type": "table",
            "attrs": {"id": "tbl-elem"},
            "content": [{
                "type": "tableRow",
                "content": [{
                    "type": "tableCell",
                    "content": [
                        {
                            "type": "paragraph",
                            "content": [
                                {
                                    "type": "text",
                                    "text": "赵太爷",
                                    "marks": [
                                        {"type": "bold"},
                                        {"type": "entityLink", "attrs": {"targetKind": "node", "targetId": CHAPTER, "targetBlockId": "q", "targetEndBlockId": "q"}}
                                    ]
                                },
                                {"type": "hardBreak", "marks": [{"type": "bold"}]},
                                {
                                    "type": "text",
                                    "text": "外链",
                                    "marks": [{"type": "underline"}, {"type": "link", "attrs": {"href": "https://example.com"}}]
                                }
                            ]
                        },
                        {
                            "type": "paragraph",
                            "content": [{
                                "type": "text",
                                "text": "札记链接",
                                "marks": [{"type": "strike"}, {"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": NOTE}}]
                            }]
                        }
                    ]
                }]
            }]
        }]
    });
    let note_with_table = json!({
        "type": "doc",
        "content": [
            {
                "type": "taskList",
                "attrs": {"id": "tl"},
                "content": [{
                    "type": "taskItem",
                    "attrs": {"id": "ti1", "checked": false, "todoId": NOTE_TODO},
                    "content": [{"type": "paragraph", "attrs": {"id": "tp1"}, "content": [{"type": "text", "text": "核对称呼"}]}]
                }]
            },
            {
                "type": "table",
                "attrs": {"id": "tbl-note"},
                "content": [{
                    "type": "tableRow",
                    "content": [{
                        "type": "tableCell",
                        "content": [{
                            "type": "paragraph",
                            "content": [
                                {"type": "text", "text": "高亮", "marks": [{"type": "highlight", "attrs": {"color": "#ff0"}}]},
                                {"type": "text", "text": "代码", "marks": [{"type": "code"}, {"type": "entityLink", "attrs": {"targetKind": "element", "targetId": ELEMENT, "targetModule": MOD_PROSE}}]}
                            ]
                        }]
                    }]
                }]
            }
        ]
    });
    let storyline_tpl_table = json!({
        "type": "doc",
        "content": [{
            "type": "table",
            "attrs": {"id": "tbl-tpl"},
            "content": [{
                "type": "tableRow",
                "content": [{
                    "type": "tableCell",
                    "content": [{
                        "type": "paragraph",
                        "content": [{
                            "type": "text",
                            "text": "模板人物格",
                            "marks": [
                                {"type": "bold"},
                                {"type": "entityLink", "attrs": {"targetKind": "element", "targetId": ELEMENT, "targetBlockId": "tbl-elem"}}
                            ]
                        }]
                    }]
                }]
            }]
        }]
    });

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "UPDATE entity_snapshot_history SET content_json=?1 WHERE id='h-3'",
        [elem_table_v1.to_string()],
    )
    .unwrap();
    c.execute(
        "UPDATE element SET content_json=?1 WHERE id=?2",
        rusqlite::params![elem_table_live.to_string(), ELEMENT],
    )
    .unwrap();
    c.execute(
        "UPDATE library_item SET body_json=?1 WHERE id=?2",
        rusqlite::params![note_with_table.to_string(), NOTE],
    )
    .unwrap();
    c.execute(
        "UPDATE storylines SET node_content_template_json=?1 WHERE id=?2",
        rusqlite::params![storyline_tpl_table.to_string(), STORYLINE],
    )
    .unwrap();
    drop(c);

    let before = source_tree_snapshot(&old.root);
    let expected = manifest::read(&old.db, BOOK).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported")
    };
    assert_eq!(before, source_tree_snapshot(&old.root));
    assert!(
        receipt
            .docs
            .iter()
            .all(|d| d.stored_exactly && d.round_trips)
    );
    assert!(
        !receipt.books[0]
            .notes
            .0
            .contains_key("history-version-differs")
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    compare(&book.view(), &expected, &lib);

    // 1. Live Prose-profile element table cell preserves bold, marked hardBreak, underline+link, joined paragraph break, and strike+material/block links!
    // A link to a note, a storyline or a category was picked in 0.1: it is
    // recorded as manual (`kernel-v5.md` §16 「从 0.1 导入」).
    let elem_doc_id = adapter::body_id(ELEMENT, MOD_PROSE);
    let elem_doc = load_prose(&lib, &elem_doc_id);
    let tbl_elem = EmbedId::parse("tbl-elem").unwrap();
    let runs = elem_doc.view().table_cell(&tbl_elem, "r0", "c0").unwrap();
    let full_text: String = runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        full_text,
        format!("赵太爷{LINE_BREAK}外链{LINE_BREAK}札记链接")
    );
    assert!(runs[0].marks.bold);
    assert!(runs.iter().any(|r| {
        r.text == "外链"
            && r.marks.underline
            && r.marks.link.as_deref() == Some("https://example.com")
    }));
    assert!(runs.iter().any(|r| r.text == "札记链接" && r.marks.strike));
    assert_eq!(
        elem_doc
            .view()
            .table_cell_entity_links_v3(&tbl_elem, "r0", "c0"),
        Some(vec![
            (
                0..3,
                EntityLinkV3 {
                    target: CHAPTER.into(),
                    kind: EntityKind::Entry,
                    module: Some(mid(MOD_PROSE)),
                    block: Some(BlockId::parse("q1").unwrap()),
                    end_block: Some(BlockId::parse("q2").unwrap()),
                    manual: false,
                }
            ),
            (
                7..11,
                EntityLinkV3 {
                    target: NOTE.into(),
                    kind: EntityKind::Entry,
                    module: None,
                    block: None,
                    end_block: None,
                    manual: true,
                }
            ),
        ])
    );

    // Historical v1 frontier of element table preserves italic cell and second column c1!
    let elem_hist = lib.history(&elem_doc_id.to_string()).unwrap();
    let v1_label = elem_hist.iter().find(|h| h.label == "periodic").unwrap();
    let elem_bytes = vec![
        lib.load_copy(&elem_doc_id.to_string())
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap(),
    ];
    let elem_v1 =
        dr_doc::prose::ProseReader::load_at(elem_doc_id, &elem_bytes, &v1_label.frontiers).unwrap();
    let v1_runs = elem_v1.view().table_cell(&tbl_elem, "r0", "c0").unwrap();
    assert_eq!(v1_runs[0].text, "旧格");
    assert!(v1_runs[0].marks.italic);
    assert_eq!(
        elem_v1.view().table_cell(&tbl_elem, "r0", "c1").unwrap()[0].text,
        "将删列"
    );

    // 2. Material note table cell preserves highlight + code + explicit-module entityLink!
    let note_doc_id = adapter::body_id(NOTE, MOD_PROSE);
    let note_doc = load_prose(&lib, &note_doc_id);
    let tbl_note = EmbedId::parse("tbl-note").unwrap();
    let note_runs = note_doc.view().table_cell(&tbl_note, "r0", "c0").unwrap();
    assert_eq!(note_runs[0].marks.highlight.as_deref(), Some("#ff0"));
    assert!(note_runs[1].marks.code);
    assert_eq!(
        note_doc
            .view()
            .table_cell_entity_links_v3(&tbl_note, "r0", "c0"),
        Some(vec![(
            2..4,
            EntityLinkV3 {
                target: ELEMENT.into(),
                kind: EntityKind::Entry,
                module: Some(mid(MOD_PROSE)),
                block: None,
                end_block: None,
                manual: false,
            }
        )])
    );

    // 3. Storyline template table cell preserves bold + block link!
    let tpl_doc_id = DocId::Template(TemplateId::for_entry_module(
        book.view().book_id(),
        &adapter::storyline_template(STORYLINE),
        &mid(MOD_PROSE),
    ));
    let tpl_doc = load_prose(&lib, &tpl_doc_id);
    let tbl_tpl = EmbedId::parse("tbl-tpl").unwrap();
    let tpl_runs = tpl_doc.view().table_cell(&tbl_tpl, "r0", "c0").unwrap();
    assert!(tpl_runs[0].marks.bold);
    assert_eq!(
        tpl_doc
            .view()
            .table_cell_entity_links_v3(&tbl_tpl, "r0", "c0"),
        Some(vec![(
            0..5,
            EntityLinkV3 {
                target: ELEMENT.into(),
                kind: EntityKind::Entry,
                module: Some(mid(MOD_PROSE)),
                block: Some(BlockId::parse("tbl-elem").unwrap()),
                end_block: None,
                manual: false,
            }
        )])
    );
    lib.close().unwrap();
}

#[test]
fn an_open_library_with_a_v2_deriver_is_not_given_v3_documents() {
    let old = fixture::build();
    let temp = tempfile::tempdir().unwrap();
    let mut config = LibraryOptions::new("k3-v3-test");
    dr_index::attach(&mut config);
    let lib = Library::open(temp.path(), config).unwrap();
    let error = run::import_into_library(&old.db, &lib, &options(&old), &mut |_| {}).unwrap_err();
    assert!(matches!(error, dr_import_v1::ImportError::Blocked(_)));
    assert!(lib.doc_info(&format!("book:{BOOK}")).unwrap().is_none());
    lib.close().unwrap();
}

#[test]
fn default_unaffiliated_lane_created_only_when_needed_and_placed_last_under_storylines() {
    use dr_import_v1::gate::Accept;

    // 1. Positive case: source has narrative-ordered unaffiliated chapter & idea,
    //    plus unaffiliated unplaced chapters (`CHAPTER_BEFORE`, `CHAPTER_UNPLACED`
    //    when unlinked), and no act drift binding -> imports with zero MappingChoices.
    let old = fixture::build();
    {
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.execute(
            "UPDATE book_act SET drift_node_id = NULL WHERE id = 'act-1'",
            [],
        )
        .unwrap();
        // Make CHAPTER_UNPLACED unaffiliated as well (still narrative_order = NULL)
        // to prove unplaced chapters never trigger or enter 未归属.
        c.execute(
            "DELETE FROM node_storyline_link WHERE node_id = ?1",
            [fixture::CHAPTER_UNPLACED],
        )
        .unwrap();
    }
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library-with-unaffiliated");
    let mut opts = Options::new("k3-v3-test");
    opts.accept = Accept::EVERYTHING;
    opts.v3 = MappingChoices::default();
    opts.old_root = Some(old.root.clone());
    opts.verify_history = true;
    opts.index = false;

    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    assert_eq!(
        before,
        source_tree_snapshot(&old.root),
        "source bytes, sizes and mtimes must never change"
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    adapter::validate(&view).unwrap();

    let storylines_root = view
        .root_entry_by_template(&tid(TPL_STORYLINES))
        .unwrap()
        .id;
    let manuscript_root = view
        .root_entry_by_template(&tid(TPL_MANUSCRIPT))
        .unwrap()
        .id;
    assert!(!storylines_root.as_str().starts_with("root-"));
    assert!(!manuscript_root.as_str().starts_with("root-"));

    let lane_children = view.children_of(Some(&storylines_root));
    assert_eq!(
        lane_children.len(),
        3,
        "two authored storylines then 未归属"
    );
    assert_eq!(lane_children[0].id.as_str(), fixture::STORYLINE_OTHER);
    assert_eq!(lane_children[1].id.as_str(), STORYLINE);
    let unaffiliated = &lane_children[2];
    assert_eq!(unaffiliated.title, "未归属");
    assert_eq!(unaffiliated.parent, Some(storylines_root.clone()));
    assert_eq!(unaffiliated.template, Some(tid(TPL_STORYLINE)));
    assert_eq!(unaffiliated.overrides, None);
    assert!(!unaffiliated.id.as_str().starts_with("root-"));
    assert_ne!(unaffiliated.id.as_str(), STORYLINE);
    assert_ne!(unaffiliated.id.as_str(), fixture::STORYLINE_OTHER);

    // Same template and level settings as standard imported storylines, with
    // home pointing at the actual returned manuscript root UUIDv7.
    let unaffiliated_settings = view.level_settings(Some(&unaffiliated.id));
    let other_settings = view.level_settings(Some(&eid(fixture::STORYLINE_OTHER)));
    assert_eq!(unaffiliated_settings, other_settings);
    assert_eq!(unaffiliated_settings.home, Some(manuscript_root.clone()));
    assert_eq!(
        unaffiliated_settings.default_template,
        Some(tid(TPL_CHAPTER))
    );
    let tpl_storyline = view.template(&tid(TPL_STORYLINE)).unwrap();
    assert_eq!(tpl_storyline.settings.home, Some(Some(manuscript_root)));
    let initial_kv = &tpl_storyline
        .modules
        .iter()
        .find(|m| m.id.as_str() == MOD_KV)
        .unwrap()
        .config
        .initial_kv;
    assert_eq!(initial_kv.len(), 1);
    assert_eq!(initial_kv[0].key, "目标");

    // 2026-12-04 作者定：视图绑一个层级 — the imported view binds the level of
    // the 0.1 storylines, so its lanes are the storylines living there.
    let timeline = &view.timeline_views_raw()[0];
    assert_eq!(timeline.level.as_ref(), Some(&storylines_root));
    assert_eq!(
        view.timeline_view_lanes(timeline),
        [
            eid(fixture::STORYLINE_OTHER),
            eid(STORYLINE),
            unaffiliated.id.clone(),
        ]
    );

    // Unaffiliated narrative-ordered chapter & idea join 未归属 without primary,
    // keeping exact narrative placements.
    for (node_id, expected_at) in [(fixture::CHAPTER_UNAFFILIATED, 18.25), (IDEA, 12.0)] {
        let entry = view.entry(&eid(node_id)).unwrap();
        assert_eq!(entry.primary, None, "{node_id} must have no primary lane");
        let hosts: Vec<_> = view
            .memberships_raw()
            .into_iter()
            .filter(|m| m.member == entry.id)
            .map(|m| m.host)
            .collect();
        assert_eq!(hosts, std::slice::from_ref(&unaffiliated.id));
        assert!(
            timeline
                .placements
                .iter()
                .any(|p| p.entry == entry.id && p.at == expected_at && p.span.is_none())
        );
    }
    // Unaffiliated nodes WITHOUT narrative_order never join 未归属 or timeline placements.
    for unplaced in [fixture::CHAPTER_BEFORE, fixture::CHAPTER_UNPLACED] {
        assert!(
            !view
                .memberships_raw()
                .iter()
                .any(|m| m.member.as_str() == unplaced)
        );
        assert!(
            !timeline
                .placements
                .iter()
                .any(|p| p.entry.as_str() == unplaced)
        );
    }
    lib.close().unwrap();

    // 2. Negative case: when every narrative-ordered node belongs to at least one
    //    storyline (even if unaffiliated nodes without narrative_order exist),
    //    未归属 is NOT created at all.
    let old_no_unaff = fixture::build();
    {
        let c = rusqlite::Connection::open(&old_no_unaff.db).unwrap();
        c.execute(
            "UPDATE book_act SET drift_node_id = NULL WHERE id = 'act-1'",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO node_storyline_link (node_id, storyline_id, is_primary) VALUES (?1, ?2, 0)",
            rusqlite::params![fixture::CHAPTER_UNAFFILIATED, STORYLINE],
        )
        .unwrap();
        c.execute(
            "UPDATE book_node SET narrative_order = NULL WHERE id = ?1",
            [IDEA],
        )
        .unwrap();
    }
    let before_no_unaff = source_tree_snapshot(&old_no_unaff.root);
    let root_no_unaff = temp.path().join("library-without-unaffiliated");
    let mut opts_no_unaff = opts.clone();
    opts_no_unaff.old_root = Some(old_no_unaff.root.clone());
    let (outcome, _) = run::import(&old_no_unaff.db, &root_no_unaff, &opts_no_unaff).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    assert_eq!(
        before_no_unaff,
        source_tree_snapshot(&old_no_unaff.root),
        "source bytes, sizes and mtimes must never change"
    );

    let lib_no_unaff = open(&root_no_unaff);
    let bytes = lib_no_unaff
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book_no_unaff =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view_no_unaff = book_no_unaff.view();
    adapter::validate(&view_no_unaff).unwrap();
    assert!(
        !view_no_unaff
            .entries_raw()
            .iter()
            .any(|e| e.title == "未归属"),
        "未归属 must not be created when no narrative-ordered unaffiliated node exists"
    );
    let sl_root = view_no_unaff
        .root_entry_by_template(&tid(TPL_STORYLINES))
        .unwrap()
        .id;
    assert_eq!(
        view_no_unaff
            .children_of(Some(&sl_root))
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        [fixture::STORYLINE_OTHER, STORYLINE]
    );
    let tv_no_unaff = &view_no_unaff.timeline_views_raw()[0];
    assert_eq!(tv_no_unaff.level.as_ref(), Some(&sl_root));
    assert_eq!(
        view_no_unaff
            .timeline_view_lanes(tv_no_unaff)
            .iter()
            .map(|l| l.as_str())
            .collect::<Vec<_>>(),
        [fixture::STORYLINE_OTHER, STORYLINE]
    );
    lib_no_unaff.close().unwrap();
}

#[test]
fn relation_import_preserves_author_fields_and_archives_old_metadata() {
    use dr_import_v1::gate::Accept;

    const RT_ALL_KINDS: &str = "custom-rt-all-seven-legacy-kinds";
    let old = fixture::build();
    {
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.execute(
            "UPDATE book_act SET drift_node_id = NULL WHERE id = 'act-1'",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO entity_relation_type (id, project_id, name, normalized_name, description, orientation, system_key, locked, source_role, target_role, created_at, updated_at) VALUES (?1, ?2, '全端点测试', '全端点测试', '覆盖七种旧端点', 'directed', NULL, 0, '起', '止', ?3, ?3)",
            rusqlite::params![RT_ALL_KINDS, BOOK, T0],
        )
        .unwrap();
        for kind in [
            "node",
            "element",
            "category",
            "storyline",
            "patch",
            "comment",
            "library_item",
        ] {
            c.execute(
                "INSERT INTO entity_relation_type_endpoint_kind (relation_type_id, side, entity_kind) VALUES (?1, 'source', ?2)",
                rusqlite::params![RT_ALL_KINDS, kind],
            )
            .unwrap();
        }
        for kind in ["node", "element", "category", "storyline", "patch"] {
            c.execute(
                "INSERT INTO entity_relation_type_endpoint_kind (relation_type_id, side, entity_kind) VALUES (?1, 'target', ?2)",
                rusqlite::params![RT_ALL_KINDS, kind],
            )
            .unwrap();
        }
    }

    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library-relation-types");
    let mut opts = Options::new("k3-v3-test");
    opts.accept = Accept::EVERYTHING;
    opts.v3 = MappingChoices::default();
    opts.old_root = Some(old.root.clone());
    opts.verify_history = true;
    opts.index = false;

    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected default relation-type import to succeed")
    };
    assert_eq!(
        before,
        source_tree_snapshot(&old.root),
        "source bytes, sizes and mtimes must never change"
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    adapter::validate(&view).unwrap();

    let all_rt = view
        .relation_type_raw(&RelationTypeId::parse(RT_ALL_KINDS).unwrap())
        .unwrap();
    assert_eq!(all_rt.name, "全端点测试");
    assert_eq!(all_rt.description, LinkedText::plain("覆盖七种旧端点"));
    assert_eq!(all_rt.direction, RelationDirection::Directed);
    let generic_id = dr_doc::catalog::generic_relation_type_id(&BookId::parse(BOOK).unwrap());
    assert!(view.relation_type(&generic_id).is_none());
    lib.close().unwrap();

    let receipt_value = |id: &str, field: &str| {
        receipt
            .originals
            .iter()
            .find(|(collection, key, f, _)| {
                collection == "relation_types" && key == id && f == field
            })
            .map(|(_, _, _, value)| serde_json::from_str::<serde_json::Value>(value).unwrap())
            .unwrap()
    };
    assert_eq!(receipt_value(RT_ALL_KINDS, "source_role"), "起");
    assert_eq!(receipt_value(RT_ALL_KINDS, "target_role"), "止");
    assert_eq!(receipt_value(REL_TYPE, "color"), "#aa5500");

    let want_originals = [
        (
            RT_ALL_KINDS.to_owned(),
            "source_kinds".to_owned(),
            vec![
                "category",
                "comment",
                "element",
                "library_item",
                "node",
                "patch",
                "storyline",
            ],
        ),
        (
            RT_ALL_KINDS.to_owned(),
            "target_kinds".to_owned(),
            vec!["category", "element", "node", "patch", "storyline"],
        ),
        (
            fixture::PATCH_RELATION.to_owned(),
            "source_kinds".to_owned(),
            vec!["patch"],
        ),
        (
            fixture::PATCH_RELATION.to_owned(),
            "target_kinds".to_owned(),
            vec!["storyline"],
        ),
        (
            REL_TYPE.to_owned(),
            "source_kinds".to_owned(),
            vec!["element"],
        ),
        (
            REL_TYPE.to_owned(),
            "target_kinds".to_owned(),
            vec!["element"],
        ),
    ];

    let mut receipt_rt: Vec<(String, String, Vec<String>)> = receipt
        .originals
        .iter()
        .filter(|(c, id, field, _)| {
            c == "relation_types" && id != generic_id.as_str() && field.ends_with("_kinds")
        })
        .map(|(_, id, field, json)| {
            let mut kinds: Vec<String> = serde_json::from_str(json).unwrap();
            kinds.sort();
            (id.clone(), field.clone(), kinds)
        })
        .collect();
    receipt_rt.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let mut expected_sorted: Vec<(String, String, Vec<String>)> = want_originals
        .iter()
        .map(|(id, f, ks)| {
            (
                id.clone(),
                f.clone(),
                ks.iter().map(|s| (*s).to_owned()).collect(),
            )
        })
        .collect();
    expected_sorted.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    assert_eq!(receipt_rt, expected_sorted);

    let target_db = dr_store::LibraryPaths::new(&root).db;
    let conn = rusqlite::Connection::open(&target_db).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, field, json FROM import_original
             WHERE collection = 'relation_types' AND id <> ?1
               AND field IN ('source_kinds', 'target_kinds')
             ORDER BY id, field",
        )
        .unwrap();
    let stored: Vec<(String, String, Vec<String>)> = stmt
        .query_map([generic_id.as_str()], |r| {
            let json: String = r.get(2)?;
            let mut kinds: Vec<String> = serde_json::from_str(&json).unwrap();
            kinds.sort();
            Ok((r.get(0)?, r.get(1)?, kinds))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(stored, expected_sorted);
}

#[test]
fn every_act_imports_as_one_ruler_pin_in_all_eight_cases_keeping_its_color() {
    use dr_import_v1::gate::Accept;

    // Part A: when a legacy book has NO acts, there is no 幕 entry and no pin.
    let old_no_acts = fixture::build();
    {
        let c = rusqlite::Connection::open(&old_no_acts.db).unwrap();
        c.execute("DELETE FROM book_act", []).unwrap();
    }
    let before_no_acts = source_tree_snapshot(&old_no_acts.root);
    let temp = tempfile::tempdir().unwrap();
    let root_no_acts = temp.path().join("library-no-acts");
    let mut opts_no_acts = Options::new("k3-v3-test");
    opts_no_acts.accept = Accept::EVERYTHING;
    opts_no_acts.v3 = MappingChoices::default();
    opts_no_acts.old_root = Some(old_no_acts.root.clone());
    opts_no_acts.verify_history = true;
    opts_no_acts.index = false;
    let (outcome_no_acts, _) = run::import(&old_no_acts.db, &root_no_acts, &opts_no_acts).unwrap();
    assert!(matches!(outcome_no_acts, Outcome::Imported(_)));
    assert_eq!(
        before_no_acts,
        source_tree_snapshot(&old_no_acts.root),
        "source bytes, sizes and mtimes must never change"
    );
    let lib_no_acts = open(&root_no_acts);
    let bytes_no_acts = lib_no_acts
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book_no_acts = BookDocV3::load(
        BookId::parse(BOOK).unwrap(),
        random_device_peer(),
        &[bytes_no_acts],
    )
    .unwrap();
    let view_no_acts = book_no_acts.view();
    adapter::validate(&view_no_acts).unwrap();
    // The 幕 template comes with every book; no act track is created.
    assert!(view_no_acts.template(&tid(TPL_ACT_TRACK)).is_some());
    assert!(
        view_no_acts
            .root_entry_by_template(&tid(TPL_ACT_TRACK))
            .is_none()
    );
    assert!(
        !view_no_acts
            .entries_raw()
            .iter()
            .any(|e| e.parent.is_none() && e.title == "幕")
    );
    let tv_no_acts = &view_no_acts.timeline_views_raw()[0];
    assert_eq!(
        tv_no_acts.level.as_ref(),
        Some(
            &view_no_acts
                .root_entry_by_template(&tid(TPL_STORYLINES))
                .unwrap()
                .id
        )
    );
    assert!(!view_no_acts.timeline_view_lanes(tv_no_acts).is_empty());
    // Only the 0.1 time pins are on the scale; no act made one.
    assert!(
        view_no_acts.timeline_views_raw()[0]
            .pins
            .iter()
            .all(|p| !p.id.as_str().starts_with("act-"))
    );
    lib_no_acts.close().unwrap();

    // Part B: comprehensive 8-case book:
    //   1. 绑定 (`act-bound` -> live unplaced `idea-bound`)
    //   2. 未绑定 (`act-unbound` -> `drift_node_id = NULL`)
    //   3. 构想已删除 (`act-missing` hard-deleted + `act-trashed` soft-deleted `deleted_at`)
    //   4. 一个构想绑多个幕 (`act-shared-1` & `act-shared-2` both bound to `idea-shared`)
    //   5. 空幕 (`act-empty` with zero chapters)
    //   6. 章节没有位置 (`act-unplaced` whose chapter has `narrative_order = NULL`)
    //   7. 构想原来就有位置 (`act-placed-idea` bound to `IDEA` at `12.0`)
    //   8. 重叠 (`act-bound` [10, 22] overlapping `act-unbound` [14, 24])
    //   Plus: placed chapter before first act (`CHAPTER_BEFORE` at book_order -5, narrative 2)
    //   generates NO act entry, and manuscript act groups remain intact.
    const IDEA_BOUND: &str = "01900000-0000-7000-8000-0000000000d3";
    const IDEA_TRASHED: &str = "01900000-0000-7000-8000-0000000000d4";
    const IDEA_SHARED: &str = "01900000-0000-7000-8000-0000000000d5";
    const IDEA_MISSING: &str = "01900000-0000-7000-8000-0000000000d9";

    let old = fixture::build();
    {
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.pragma_update(None, "foreign_keys", false).unwrap();
        c.execute("DELETE FROM book_act", []).unwrap();
        // Give CHAPTER_BEFORE a narrative placement before the first act to verify
        // pre-first-act chapters still never generate an act entry.
        c.execute(
            "UPDATE book_node SET narrative_order = 2.0 WHERE id = ?1",
            [fixture::CHAPTER_BEFORE],
        )
        .unwrap();
        c.execute(
            "INSERT INTO node_storyline_link (node_id, storyline_id, is_primary) VALUES (?1, ?2, 1)",
            rusqlite::params![fixture::CHAPTER_BEFORE, STORYLINE],
        )
        .unwrap();

        for (id, title, group, deleted_at) in [
            (IDEA_BOUND, "幕绑定构想", Some(SUBGROUP), None),
            (IDEA_TRASHED, "已删幕构想", Some(GROUP), Some(T1)),
            (IDEA_SHARED, "多幕共用构想", Some(GROUP), None),
        ] {
            c.execute(
                "INSERT INTO book_node (id, project_id, title, summary, book_order, narrative_order, writing_status, kind, drift_group_id, position_x, position_y, deleted_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, '', NULL, NULL, 'drifting', 'drift', ?4, 15.0, -25.0, ?5, ?6, ?6)",
                rusqlite::params![id, BOOK, title, group, deleted_at, T0],
            )
            .unwrap();
            c.execute(
                "INSERT INTO node_content (node_id, content_json, created_at, updated_at) VALUES (?1, '{}', ?2, ?2)",
                rusqlite::params![id, T0],
            )
            .unwrap();
        }

        for (id, name, color, start_order, drift) in [
            (
                "act-bound",
                "第一幕·绑定",
                Some("#aa0000"),
                0.0,
                Some(IDEA_BOUND),
            ),
            ("act-unbound", "第二幕·未绑", Some("#bb1100"), 10.0, None),
            (
                "act-missing",
                "第三幕·硬删构想",
                Some("#cc2200"),
                20.0,
                Some(IDEA_MISSING),
            ),
            (
                "act-trashed",
                "第四幕·回收站构想",
                Some("#dd3300"),
                30.0,
                Some(IDEA_TRASHED),
            ),
            (
                "act-shared-1",
                "第五幕·共用甲",
                Some("#ee4400"),
                40.0,
                Some(IDEA_SHARED),
            ),
            (
                "act-shared-2",
                "第六幕·共用乙",
                Some("#ff5500"),
                50.0,
                Some(IDEA_SHARED),
            ),
            ("act-empty", "第七幕·空幕", None, 60.0, None),
            ("act-unplaced", "第八幕·无位置章节", None, 70.0, None),
            (
                "act-placed-idea",
                "第九幕·已有位置构想",
                Some("#1166aa"),
                80.0,
                Some(IDEA),
            ),
        ] {
            c.execute(
                "INSERT INTO book_act (id, project_id, name, color, start_order, drift_node_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                rusqlite::params![id, BOOK, name, color, start_order, drift, T0],
            )
            .unwrap();
        }

        // Reuse existing fixture chapters in act-bound (CHAPTER at book_order=5, narrative=10;
        // CHAPTER_UNPLACED at book_order=12 -> move to 8, narrative=NULL) and act-unbound
        // (CHAPTER_UNAFFILIATED at book_order=25 -> move to 15, narrative=20.0), then add the rest.
        c.execute(
            "UPDATE book_node SET book_order = 8.0 WHERE id = ?1",
            [fixture::CHAPTER_UNPLACED],
        )
        .unwrap();
        c.execute(
            "UPDATE book_node SET book_order = 15.0, narrative_order = 20.0 WHERE id = ?1",
            [fixture::CHAPTER_UNAFFILIATED],
        )
        .unwrap();

        for (id, title, book_order, narrative_order) in [
            (
                "01900000-0000-7000-8000-0000000000c5",
                "绑定幕末章",
                6.0,
                Some(18.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000c6",
                "未绑幕首章",
                12.0,
                Some(14.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000c7",
                "硬删幕章",
                22.0,
                Some(30.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000c8",
                "回收站幕章",
                32.0,
                Some(36.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000c9",
                "共用甲章",
                42.0,
                Some(42.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000ca",
                "共用乙章",
                52.0,
                Some(50.0),
            ),
            (
                "01900000-0000-7000-8000-0000000000cb",
                "无叙事序幕章",
                72.0,
                None,
            ),
            (
                "01900000-0000-7000-8000-0000000000cc",
                "已摆构想幕章",
                82.0,
                Some(60.0),
            ),
        ] {
            c.execute(
                "INSERT INTO book_node (id, project_id, title, summary, book_order, narrative_order, writing_status, kind, position_x, position_y, created_at, updated_at)
                 VALUES (?1, ?2, ?3, '', ?4, ?5, 'draft', 'chapter', 0.0, 0.0, ?6, ?6)",
                rusqlite::params![id, BOOK, title, book_order, narrative_order, T0],
            )
            .unwrap();
            c.execute(
                "INSERT INTO node_content (node_id, content_json, created_at, updated_at) VALUES (?1, '{}', ?2, ?2)",
                rusqlite::params![id, T0],
            )
            .unwrap();
            c.execute(
                "INSERT INTO node_storyline_link (node_id, storyline_id, is_primary) VALUES (?1, ?2, 1)",
                rusqlite::params![id, STORYLINE],
            )
            .unwrap();
        }
    }

    let before = source_tree_snapshot(&old.root);
    let root = temp.path().join("library-eight-cases");
    let mut opts = Options::new("k3-v3-test");
    opts.accept = Accept::EVERYTHING;
    opts.v3 = MappingChoices::default();
    opts.old_root = Some(old.root.clone());
    opts.verify_history = true;
    opts.index = false;

    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected default 8-case act-track import to succeed")
    };
    assert_eq!(
        before,
        source_tree_snapshot(&old.root),
        "source bytes, sizes and mtimes must never change"
    );

    // 2026-12-04 作者定：幕变成标尺钉 — nothing is lost when two acts share one
    // idea or when an act's idea already has a place: a pin binds an entry
    // without moving it, and two pins may bind the same one. Neither note is
    // in the structured Receipt or in import-v1/summary.md any more.
    let book_rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    let summary_md = std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
    for gone in [
        "act-binding-shared-idea-split",
        "act-binding-kept-existing-placement",
    ] {
        assert!(!book_rec.notes.0.contains_key(gone), "{gone}");
        assert!(!summary_md.contains(gone), "{gone}");
    }
    // TRL-045: the report says what became of the acts.
    let c = rusqlite::Connection::open(&old.db).unwrap();
    let acts: i64 = c
        .query_row("SELECT COUNT(*) FROM book_act", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        book_rec.notes.0.get("act-became-pin").copied(),
        usize::try_from(acts).ok()
    );
    assert!(
        summary_md.contains(&format!("幕变成了时间线上的标尺钉（{acts} 处")),
        "{summary_md}"
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    adapter::validate(&view).unwrap();

    // No outline / act-binding relation created.
    assert!(
        !view
            .relation_types()
            .iter()
            .any(|rt| rt.name == "大纲" || rt.id.as_str().contains("act"))
    );
    assert!(
        !view
            .relations_raw()
            .iter()
            .any(|r| r.id.as_str().starts_with("import-act-binding-"))
    );

    // 2026-12-04 作者定：幕变成标尺钉 — no 幕 entry and no act track are made;
    // the 幕 template still comes with the book.
    assert!(view.template(&tid(TPL_ACT_TRACK)).is_some());
    assert!(view.root_entry_by_template(&tid(TPL_ACT_TRACK)).is_none());
    assert!(
        !view
            .entries_raw()
            .iter()
            .any(|e| e.parent.is_none() && e.title == "幕")
    );
    // 2026-12-04 作者定：视图绑一个层级 — the view binds the level of the 0.1
    // storylines, so its lanes are the storylines living there.
    let timeline = &view.timeline_views_raw()[0];
    let storylines_root = view
        .root_entry_by_template(&tid(TPL_STORYLINES))
        .unwrap()
        .id;
    assert_eq!(timeline.level.as_ref(), Some(&storylines_root));
    assert_eq!(
        view.timeline_view_lanes(timeline),
        view.children_of(Some(&storylines_root))
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>()
    );

    // Manuscript act groups under 书稿 remain intact, with CHAPTER_BEFORE first.
    let manuscript_root = view
        .root_entry_by_template(&tid(TPL_MANUSCRIPT))
        .unwrap()
        .id;
    assert_eq!(
        view.children_of(Some(&manuscript_root))
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        [
            fixture::CHAPTER_BEFORE,
            "act-bound",
            "act-unbound",
            "act-missing",
            "act-trashed",
            "act-shared-1",
            "act-shared-2",
            "act-empty",
            "act-unplaced",
            "act-placed-idea",
        ]
    );

    // No synthetic act entry is made anywhere: each act's name is on exactly one
    // entry, the level under 书稿 that holds its chapters. The ideas an act
    // binds keep their own homes.
    for name in [
        "第一幕·绑定",
        "第二幕·未绑",
        "第三幕·硬删构想",
        "第四幕·回收站构想",
        "第五幕·共用甲",
        "第六幕·共用乙",
        "第七幕·空幕",
        "第八幕·无位置章节",
        "第九幕·已有位置构想",
    ] {
        assert_eq!(
            view.entries_raw()
                .iter()
                .filter(|e| e.title == name)
                .count(),
            1,
            "{name}"
        );
    }
    assert_eq!(
        view.entry(&eid(IDEA_BOUND)).unwrap().parent,
        Some(eid(SUBGROUP))
    );
    assert_eq!(
        view.entry(&eid(IDEA_SHARED)).unwrap().parent,
        Some(eid(GROUP))
    );
    assert_eq!(view.entry(&eid(IDEA)).unwrap().parent, Some(eid(SUBGROUP)));
    // A pin binds an idea without hanging it anywhere: nothing is hung on an
    // act, and the trashed idea is bound to nothing.
    let acts = [
        "act-bound",
        "act-unbound",
        "act-missing",
        "act-trashed",
        "act-shared-1",
        "act-shared-2",
        "act-empty",
        "act-unplaced",
        "act-placed-idea",
    ];
    assert!(
        !view
            .memberships_raw()
            .iter()
            .any(|m| acts.contains(&m.host.as_str()))
    );
    for id in [IDEA_BOUND, IDEA_SHARED, IDEA_TRASHED] {
        assert!(
            !view.memberships_raw().iter().any(|m| m.member == eid(id)),
            "{id} must stay where it was"
        );
    }

    let placement_of = |id: &EntryId| -> Option<(f64, Option<f64>)> {
        timeline
            .placements
            .iter()
            .find(|p| &p.entry == id)
            .map(|p| (p.at, p.span))
    };
    // 2026-12-04 作者定：幕变成标尺钉 — every act is one 标尺钉 of the default
    // view, keeping its name and colour, over the stretch from the first to
    // the last of the live chapters in it (each four wide).
    let shape = |id: &str| {
        let pin = timeline
            .pins
            .iter()
            .find(|p| p.id.as_str() == id)
            .unwrap_or_else(|| panic!("act {id} is one pin"));
        (
            pin.at,
            pin.span,
            pin.label.as_str(),
            pin.color.as_deref(),
            pin.entry.as_ref().map(|e| e.to_string()),
        )
    };
    for id in acts {
        assert_eq!(
            timeline.pins.iter().filter(|p| p.id.as_str() == id).count(),
            1
        );
    }
    // Case 1 (`绑定`) + Case 8 (`重叠` with Case 2): first chapter at 10.0,
    // single-point pin bound to the live idea.
    assert_eq!(
        shape("act-bound"),
        (
            10.0,
            None,
            "第一幕·绑定",
            Some("#aa0000"),
            Some(IDEA_BOUND.to_string())
        )
    );
    // Case 2 (`未绑定`) + Case 8 (`重叠`): first chapter at 14.0.
    assert_eq!(
        shape("act-unbound"),
        (14.0, None, "第二幕·未绑", Some("#bb1100"), None)
    );
    // Case 3a (`构想已删除` hard-missing) and 3b (soft-trashed): the pin stays,
    // bound to nothing.
    assert_eq!(
        shape("act-missing"),
        (30.0, None, "第三幕·硬删构想", Some("#cc2200"), None)
    );
    assert_eq!(
        shape("act-trashed"),
        (36.0, None, "第四幕·回收站构想", Some("#dd3300"), None)
    );
    // Case 4 (`一个构想绑多个幕`): both pins bind the one idea, so nothing is
    // split and no synthetic entry is made.
    assert_eq!(
        shape("act-shared-1"),
        (
            42.0,
            None,
            "第五幕·共用甲",
            Some("#ee4400"),
            Some(IDEA_SHARED.to_string())
        )
    );
    assert_eq!(
        shape("act-shared-2"),
        (
            50.0,
            None,
            "第六幕·共用乙",
            Some("#ff5500"),
            Some(IDEA_SHARED.to_string())
        )
    );
    // Case 5 (`空幕`) & Case 6 (`章节没有位置`): no chapter with a place, so one
    // point at the end of the scale, after the cards that went there (the two
    // chapters without a place, at 65.0 and 70.0).
    let mut tail: Vec<f64> = [
        fixture::CHAPTER_UNPLACED,
        "01900000-0000-7000-8000-0000000000cb",
    ]
    .iter()
    .map(|id| placement_of(&eid(id)).expect("placed at the end").0)
    .collect();
    tail.sort_by(f64::total_cmp);
    assert_eq!(tail, [65.0, 70.0]);
    assert_eq!(shape("act-empty"), (75.0, None, "第七幕·空幕", None, None));
    assert_eq!(
        shape("act-unplaced"),
        (80.0, None, "第八幕·无位置章节", None, None)
    );
    // Case 7 (`构想原来就有位置`): the pin binds the idea and leaves its own
    // place alone.
    assert_eq!(
        shape("act-placed-idea"),
        (
            60.0,
            None,
            "第九幕·已有位置构想",
            Some("#1166aa"),
            Some(IDEA.to_string())
        )
    );
    assert_eq!(placement_of(&eid(IDEA)), Some((12.0, None)));

    lib.close().unwrap();
}

/// 0.1 chapters on a storyline with no narrative position
/// (`book_node.narrative_order` NULL) go after the last card on the scale, a
/// card's width plus one apart, so the timeline does not draw them on top of
/// each other (`VIEW-LANE-MEMBERS-PLACED`, `kernel-v5.md` §4).
#[test]
fn chapters_without_a_narrative_position_are_placed_a_card_apart_after_the_last_card() {
    let mut seeded = dr_samples::a_q().unwrap();
    let chapters: Vec<_> = seeded.book.view().chapters();
    assert_eq!(chapters.len(), 9);
    // The first three keep their places (10, 20, 30, all in the first act);
    // the other six never had one.
    let unplaced: Vec<EntryId> = chapters[3..].iter().map(|c| eid(c.id.as_str())).collect();
    let ids: Vec<_> = chapters[3..].iter().map(|c| c.id.clone()).collect();
    seeded
        .book
        .edit(dr_model::Origin::Import, |t| {
            for id in &ids {
                t.node(id)?.narrative_order(None)?;
            }
            Ok(())
        })
        .0
        .unwrap();
    assert!(
        seeded.book.view().chapters()[3..]
            .iter()
            .all(|c| c.narrative_order.is_none())
    );
    let mut doc = BookDocV3::create(seeded.book.book_id().clone(), random_device_peer()).unwrap();
    doc.edit(dr_model::Origin::Import, |t| {
        adapter::sync_catalog(
            t,
            &seeded.book.view(),
            &MappingChoices::default(),
            &adapter::ProjectedLines::default(),
        )
    })
    .0
    .unwrap();
    let view = doc.view();
    adapter::validate(&view).unwrap();
    let timeline = &view.timeline_views_raw()[0];
    let at = |id: &EntryId| {
        let p = timeline
            .placements
            .iter()
            .find(|p| &p.entry == id)
            .unwrap_or_else(|| panic!("{id} is on the scale"));
        (p.at, p.span)
    };
    for (chapter, expected) in chapters[..3].iter().zip([10.0, 20.0, 30.0]) {
        assert_eq!(at(&eid(chapter.id.as_str())), (expected, None));
    }
    let mut made_up: Vec<(f64, Option<f64>)> = unplaced.iter().map(at).collect();
    made_up.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        made_up,
        [35.0, 40.0, 45.0, 50.0, 55.0, 60.0].map(|a| (a, None))
    );
    // 2026-12-04 作者定：幕变成标尺钉 — the first act is one pin over its placed
    // chapters as drawn (10 to 34); the second has none, so it is one point at
    // the end of the scale, after the cards that went there.
    let pin = |label: &str| {
        let p = timeline
            .pins
            .iter()
            .find(|p| p.label == label)
            .unwrap_or_else(|| panic!("pin {label}"));
        (p.at, p.span)
    };
    assert_eq!(pin("上 未庄"), (10.0, None));
    assert_eq!(pin("下 革命"), (65.0, None));
    assert!(view.root_entry_by_template(&tid(TPL_ACT_TRACK)).is_none());
    // No two cards without a span are closer than the width they are drawn.
    let mut spanless: Vec<f64> = timeline
        .placements
        .iter()
        .filter(|p| p.span.is_none())
        .map(|p| p.at)
        .collect();
    spanless.sort_by(f64::total_cmp);
    assert_eq!(spanless.len(), 3 + 6);
    for pair in spanless.windows(2) {
        assert!(
            pair[1] - pair[0] >= DEFAULT_PLACEMENT_SPAN,
            "cards at {} and {} overlap",
            pair[0],
            pair[1]
        );
    }
}

/// The sample book, its first chapters put on two storylines at `at` and
/// every pin of its own replaced by `pins`, as format 5 has it.
fn timeline_of(chapters: &[(f64, &[usize])], pins: &[(&str, f64)]) -> (BookDocV3, Vec<EntryId>) {
    let mut seeded = dr_samples::a_q().unwrap();
    let view = seeded.book.view();
    let nodes: Vec<_> = view.nodes();
    let ids: Vec<_> = view.chapters().into_iter().map(|c| c.id).collect();
    let mut lines: Vec<_> = view.storylines().into_iter().map(|s| s.id).collect();
    let old_pins: Vec<_> = view.time_pins().into_iter().map(|p| p.id).collect();
    if lines.len() < 2 {
        lines.push(
            dr_model::import_v1::StorylineId::parse("01900000-0000-7000-8000-00000000a0b1")
                .unwrap(),
        );
    }
    seeded
        .book
        .edit(dr_model::Origin::Import, |t| {
            t.storyline(&lines[1])?.name("支线")?;
            for node in &nodes {
                t.node(&node.id)?.narrative_order(None)?;
                for line in &node.storylines {
                    t.node(&node.id)?.remove_storyline(line)?;
                }
            }
            for (id, (at, on)) in ids.iter().zip(chapters) {
                t.node(id)?.narrative_order(Some(*at))?;
                for line in *on {
                    t.node(id)?.add_storyline(&lines[*line])?;
                }
            }
            for id in &old_pins {
                t.purge(dr_doc::import_v1::Collection::TimePins, id.as_str())?;
            }
            for (label, at) in pins {
                t.time_pin(&TimePinId::parse(&format!("pin-{label}")).unwrap())?
                    .label(label)?
                    .narrative_order(*at)?;
            }
            Ok(())
        })
        .0
        .unwrap();
    let mut doc = BookDocV3::create(seeded.book.book_id().clone(), random_device_peer()).unwrap();
    doc.edit(dr_model::Origin::Import, |t| {
        adapter::sync_catalog(
            t,
            &seeded.book.view(),
            &MappingChoices::default(),
            &adapter::ProjectedLines::default(),
        )
    })
    .0
    .unwrap();
    adapter::validate(&doc.view()).unwrap();
    let placed = ids
        .iter()
        .take(chapters.len())
        .map(|id| eid(id.as_str()))
        .collect();
    (doc, placed)
}

fn cards_at(doc: &BookDocV3, entries: &[EntryId]) -> Vec<f64> {
    let timeline = &doc.view().timeline_views_raw()[0];
    entries
        .iter()
        .map(|id| {
            let card = timeline.placements.iter().find(|p| &p.entry == id);
            card.unwrap_or_else(|| panic!("{id} is on the scale")).at
        })
        .collect()
}

fn pin_at(doc: &BookDocV3, label: &str) -> f64 {
    let timeline = &doc.view().timeline_views_raw()[0];
    let pin = timeline.pins.iter().find(|p| p.label == label);
    pin.unwrap_or_else(|| panic!("pin {label}")).at
}

/// 0.1 let chapters of one storyline stand on each other; here a lane's
/// cards never do (`VIEW-LANE-CARDS-APART`). The scale opens where they are
/// too close, and everything after moves on by as much: the other lanes and
/// the pins keep their order to them (2026-12-28).
#[test]
fn a_crowded_storyline_opens_the_scale_for_everything_after_it() {
    const A: &[usize] = &[0];
    const B: &[usize] = &[1];
    let (doc, placed) = timeline_of(
        &[
            (0.0, A),
            // Three within a card's length of the first, the last two at
            // the same place.
            (1.0, A),
            (1.5, A),
            (1.5, A),
            // On the other storyline, before and after the crowd.
            (0.5, B),
            (6.0, B),
            // On both.
            (7.0, &[0, 1]),
        ],
        &[("在挤的中间", 1.25), ("一年后", 5.0), ("最早", -3.0)],
    );
    let at = cards_at(&doc, &placed);
    assert_eq!(at[..2], [0.0, 4.0]);
    let tied = [at[2].min(at[3]), at[2].max(at[3])];
    assert_eq!(tied, [8.0, 12.0], "two at one place, one after the other");
    // The second card opened the scale by 3, the third by 6.5, the fourth by
    // 10.5: what comes after has moved by that too.
    assert_eq!(at[4], 0.5, "what comes before the crowd stays");
    assert_eq!(at[5], 6.0 + 10.5);
    // `7` on both lanes: 1 after the card at 6 on the other storyline.
    assert_eq!(at[6], at[5] + 4.0);
    assert_eq!(pin_at(&doc, "最早"), -3.0);
    assert_eq!(pin_at(&doc, "在挤的中间"), 1.25 + 3.0);
    assert_eq!(pin_at(&doc, "一年后"), 5.0 + 10.5);
    // Everything along the scale is in the order it had.
    let was = [0.0, 1.0, 1.5, 1.5, 0.5, 6.0, 7.0];
    let old_pins = [("在挤的中间", 1.25), ("一年后", 5.0), ("最早", -3.0)];
    for (i, a) in was.iter().enumerate() {
        for (j, b) in was.iter().enumerate() {
            assert!(a >= b || at[i] < at[j], "{a} before {b}");
        }
        for (label, pin) in old_pins {
            assert_eq!(*a < pin, at[i] < pin_at(&doc, label), "{a} and {label}");
        }
    }
    // An act starts where its first placed chapter does.
    let acts: Vec<f64> = doc.view().timeline_views_raw()[0]
        .pins
        .iter()
        .filter(|p| p.label.starts_with('上') || p.label.starts_with('下'))
        .map(|p| p.at)
        .collect();
    assert!(acts.contains(&0.0), "{acts:?}");
}

/// A timeline without crowding comes over number for number, also where two
/// cards touch or stand at one place on different storylines.
#[test]
fn a_timeline_without_crowding_comes_over_as_it_was() {
    let was: [(f64, &[usize]); 6] = [
        (-2.5, &[0]),
        (1.5, &[0]),
        (1.5, &[1]),
        (5.5, &[0, 1]),
        (100.25, &[1]),
        (100.25, &[0]),
    ];
    let (doc, placed) = timeline_of(&was, &[("一年后", 50.125), ("同处", 1.5)]);
    assert_eq!(cards_at(&doc, &placed), was.map(|(at, _)| at));
    assert_eq!(pin_at(&doc, "一年后"), 50.125);
    assert_eq!(pin_at(&doc, "同处"), 1.5);
}

#[test]
fn unified_entry_v4_side_documents_summary_copy_and_format3_resume_guard() {
    // 1. Even when a 0.1 book has zero writing_day rows and zero snapshot
    //    history rows, both `stats:<book>` and `checkpoints:<book>` are
    //    stored at their deterministic genesis only, `summary_zh` reflects
    //    the unified-entry model without retired template split terms, and
    //    the source directory stays untouched (bytes + mtime). (A book with
    //    history gets one checkpoint per row: `compare`.)
    let old = fixture::build();
    {
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.execute("DELETE FROM writing_day", []).unwrap();
        c.execute("DELETE FROM entity_snapshot_history", [])
            .unwrap();
        // Every chapter at one place of one storyline.
        c.execute(
            "UPDATE book_node SET narrative_order = 1.0 WHERE kind = 'chapter' AND project_id = ?1",
            [BOOK],
        )
        .unwrap();
        c.execute(
            "INSERT OR IGNORE INTO node_storyline_link (node_id, storyline_id, is_primary)
             SELECT id, ?2, 0 FROM book_node WHERE kind = 'chapter' AND project_id = ?1",
            rusqlite::params![BOOK, STORYLINE],
        )
        .unwrap();
    }
    let before = source_tree_snapshot(&old.root);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library-zero-writing-days");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported")
    };
    assert_eq!(
        source_tree_snapshot(&old.root),
        before,
        "source bytes, sizes and mtimes must never change"
    );

    let summary_md = std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
    assert_eq!(summary_md, dr_import_v1::receipt::summary_zh(&receipt));
    assert!(summary_md.contains("条目模板的初始正文，新建条目照它开头"));
    // TRL-045: the report says that the chapters standing on each other were
    // moved apart.
    assert!(summary_md.contains("先后没变"), "{summary_md}");
    for banned in [
        "层级模板",
        "叶子模板",
        "层级模版",
        "叶子模版",
        "leaf template",
        "level template",
        "v2",
        "v3",
    ] {
        assert!(
            !summary_md.contains(banned),
            "summary.md must not mention {banned:?}: {summary_md}"
        );
    }

    let book_id = BookId::parse(BOOK).unwrap();
    let lib = open(&root);
    let stats_vv = {
        let h = lib
            .open_doc(&format!("stats:{BOOK}"), dr_store::OpenDoc::Existing)
            .unwrap();
        let b = book_id.clone();
        let (days, vv) = h
            .read(move |d| {
                let days = dr_doc::side::BorrowedStats::new(d, &b)
                    .unwrap()
                    .view()
                    .writing_days();
                (days, d.oplog_vv())
            })
            .unwrap();
        h.close();
        assert!(days.is_empty());
        vv
    };
    let fresh_stats =
        dr_doc::side::StatsDoc::create(book_id.clone(), random_device_peer()).unwrap();
    assert_eq!(stats_vv, fresh_stats.version());

    let cp_vv = {
        let h = lib
            .open_doc(&format!("checkpoints:{BOOK}"), dr_store::OpenDoc::Existing)
            .unwrap();
        let b = book_id.clone();
        let (entries, vv) = h
            .read(move |d| {
                let entries = dr_doc::side::BorrowedCheckpoints::new(d, &b)
                    .unwrap()
                    .view()
                    .entry_checkpoints();
                (entries, d.oplog_vv())
            })
            .unwrap();
        h.close();
        assert!(entries.is_empty());
        vv
    };
    let fresh_cp = dr_doc::side::CheckpointsDoc::create(book_id, random_device_peer()).unwrap();
    assert_eq!(cp_vv, fresh_cp.version());
    lib.close().unwrap();

    // 2. Interrupted imports before RD cannot replay into RD's genesis.
    let interrupted = temp.path().join("library-interrupted-before-rd");
    let opts = options(&old);
    let cancel = opts.cancel.clone();
    let (first, _) = run::import_with(&old.db, &interrupted, &opts, &mut |p| {
        if p.step == dr_import_v1::progress::Step::Bodies && p.done == 1 {
            cancel.now();
        }
    })
    .unwrap();
    assert!(matches!(first, Outcome::Imported(r) if r.books[0].status == "importing"));
    {
        let db_path = dr_store::LibraryPaths::new(&interrupted).db;
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let cur: String = conn
            .query_row(
                "SELECT value FROM local_state WHERE scope = 'import-v1-kernel' AND key = ?1",
                [BOOK],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            cur.starts_with("5-g6:"),
            "the mapping key must carry the format and genesis, got {cur}"
        );
        let pre_rd_marker = cur.replacen("5-g6:", "5:", 1);
        conn.execute(
            "UPDATE local_state SET value = ?1 WHERE scope = 'import-v1-kernel' AND key = ?2",
            rusqlite::params![&pre_rd_marker, BOOK],
        )
        .unwrap();
    }
    let err = run::import(&old.db, &interrupted, &options(&old)).unwrap_err();
    assert!(
        matches!(&err, dr_import_v1::ImportError::Invalid(m) if m.contains("mapping policy")),
        "expected refusal to resume a catalog from before RD, got {err:?}"
    );
    assert_eq!(
        source_tree_snapshot(&old.root),
        before,
        "source bytes, sizes and mtimes must never change"
    );
}

#[test]
fn asset_import_keeps_comments_and_file_links_and_reports_retired_relation_ends() {
    use dr_model::id::AssetFolderId;
    use dr_model::shared::{EntityRef, MaterialRegion};
    use serde_json::json;

    const ASSET_PDF: &str = "01900000-0000-7000-8000-0000000000ab";
    const PDF_ITEM: &str = "01900000-0000-7000-8000-0000000000f3";
    const MF_REF: &str = "01900000-0000-7000-8000-000000000082";
    const MF_ARCH: &str = "01900000-0000-7000-8000-000000000083";
    const IDEA_LINKING: &str = "01900000-0000-7000-8000-0000000000d9";
    const BOOK_NO_NOTES: &str = "01900000-0000-7000-8000-000000000002";
    const ASSET_B2: &str = "01900000-0000-7000-8000-0000000000ac";
    const IMAGE_B2: &str = "01900000-0000-7000-8000-0000000000f4";
    const IMAGE_NO_FILE: &str = "01900000-0000-7000-8000-0000000000f5";
    const PDF_BYTES: &[u8] = b"%PDF-1.4\nsynthetic-pdf-for-step7\n%%EOF";

    let old = fixture::build();
    let pdf_dir = old.root.join("assets").join(BOOK).join(ASSET_PDF);
    std::fs::create_dir_all(&pdf_dir).unwrap();
    std::fs::write(pdf_dir.join("source.pdf"), PDF_BYTES).unwrap();

    let img_b2_dir = old.root.join("assets").join(BOOK_NO_NOTES).join(ASSET_B2);
    std::fs::create_dir_all(&img_b2_dir).unwrap();
    std::fs::write(img_b2_dir.join("source.png"), IMAGE_BYTES).unwrap();

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();

    // Nested media-only folders ("参考图" -> "建筑") with zero text notes.
    c.execute(
        "INSERT INTO material_folder (id, project_id, name, parent_folder_id, created_at, updated_at) VALUES (?1, ?2, '参考图', NULL, ?3, ?3)",
        rusqlite::params![MF_REF, BOOK, T0],
    )
    .unwrap();
    c.execute(
        "INSERT INTO material_folder (id, project_id, name, parent_folder_id, created_at, updated_at) VALUES (?1, ?2, '建筑', ?3, ?4, ?4)",
        rusqlite::params![MF_ARCH, BOOK, MF_REF, T0],
    )
    .unwrap();
    c.execute(
        "UPDATE library_item SET folder_id = ?1 WHERE id = ?2",
        rusqlite::params![MF_ARCH, IMAGE],
    )
    .unwrap();

    // PDF asset + library_item in the note folder 「资料」: a folder holding
    // both is rebuilt on both sides.
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'pdf', 'application/pdf', ?3, ?4, NULL, NULL, ?5)",
        rusqlite::params![
            ASSET_PDF,
            BOOK,
            PDF_BYTES.len() as i64,
            sha256_bytes(PDF_BYTES),
            T0
        ],
    )
    .unwrap();
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '城防志.pdf', 'pdf', ?3, NULL, NULL, NULL, NULL, 2, ?4, ?4, NULL, ?5, 0)",
        rusqlite::params![PDF_ITEM, BOOK, ASSET_PDF, T0, FOLDER],
    )
    .unwrap();
    // An image material whose file row is gone (damaged 0.1 data): a link
    // to it has nothing to point at.
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '缺图', 'image', '01900000-0000-7000-8000-0000000000ad', NULL, NULL, NULL, NULL, 3, ?3, ?3, NULL, NULL, 0)",
        rusqlite::params![IMAGE_NO_FILE, BOOK, T0],
    )
    .unwrap();

    // Page-2 region comment on the PDF item, plus a direct relation between IMAGE and CHAPTER.
    let pdf_comment_body = json!({
        "type": "doc",
        "content": [{"type": "paragraph", "content": [{"type": "text", "text": "未庄的城门尺寸"}]}]
    })
    .to_string();
    c.execute(
        "INSERT INTO comment (id, project_id, kind, target_kind, target_id, target_block_id, anchor_json, author_kind, author_id, author_name, body_json, status, priority, source, metadata_json, target_block_ids_json, resolved_at, created_at, updated_at) VALUES ('region-pdf', ?1, 'note', 'library_item', ?2, NULL, '{\"region\":{\"v\":1,\"page\":2,\"x\":0.2,\"y\":0.3,\"w\":0.4,\"h\":0.1}}', 'user', NULL, NULL, ?3, 'open', NULL, 'manual', NULL, '[]', NULL, ?4, ?4)",
        rusqlite::params![BOOK, PDF_ITEM, pdf_comment_body, T1],
    )
    .unwrap();
    let generic = format!("system:generic-association:{BOOK}");
    c.execute(
        "INSERT INTO entity_relation (id, project_id, from_kind, from_id, to_kind, to_id, relation_type_id, created_at, updated_at) VALUES ('rel-img-chapter', ?1, 'library_item', ?2, 'node', ?3, ?4, ?5, ?5)",
        rusqlite::params![BOOK, IMAGE, CHAPTER, generic, T0],
    )
    .unwrap();

    c.execute(
        "INSERT INTO entity_relation_type (id, project_id, name, normalized_name, description, orientation, system_key, locked, source_role, target_role, created_at, updated_at) VALUES ('rd-import-type', ?1, '证据指向', '证据指向', '合成关系', 'directed', NULL, 0, '源', '证据', ?2, ?2)",
        rusqlite::params![BOOK,T0],
    ).unwrap();
    for (id, kind, from, at) in [
        ("rd-pair-first", "element", ELEMENT, T0),
        ("rd-pair-second", "node", IDEA, T1),
        ("rd-pdf", "library_item", PDF_ITEM, T0),
        ("rd-comment", "comment", COMMENT, T0),
        ("rd-todo", "comment", NOTE_TODO, T0),
    ] {
        c.execute("INSERT INTO entity_relation (id,project_id,from_kind,from_id,to_kind,to_id,relation_type_id,created_at,updated_at) VALUES (?1,?2,?3,?4,'node',?5,'rd-import-type',?6,?6)",
            rusqlite::params![id, BOOK,kind,from,CHAPTER,at]).unwrap();
    }

    // Seed-only idea linking IMAGE (a link to its file), the image without a
    // file (plain text + receipt entry) and NOTE (stays linked).
    let linking_prose = json!({
        "type": "doc",
        "content": [{
            "type": "paragraph",
            "attrs": {"id": "p-link"},
            "content": [
                {"type": "text", "text": "参见"},
                {
                    "type": "text",
                    "text": "插图原件",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": IMAGE}}]
                },
                {"type": "text", "text": "、"},
                {
                    "type": "text",
                    "text": "缺图",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": IMAGE_NO_FILE}}]
                },
                {"type": "text", "text": "与"},
                {
                    "type": "text",
                    "text": "待查笔记",
                    "marks": [{"type": "entityLink", "attrs": {"targetKind": "library_item", "targetId": NOTE}}]
                }
            ]
        }]
    })
    .to_string();
    c.execute(
        "INSERT INTO book_node (id, project_id, title, summary, book_order, narrative_order, writing_status, kind, drift_group_id, position_x, position_y, created_at, updated_at) VALUES (?1, ?2, '考据附记', '', NULL, NULL, 'drifting', 'drift', ?3, 0, 0, ?4, ?4)",
        rusqlite::params![IDEA_LINKING, BOOK, GROUP, T0],
    )
    .unwrap();
    c.execute(
        "INSERT INTO node_content (node_id, content_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
        rusqlite::params![IDEA_LINKING, linking_prose, T0],
    )
    .unwrap();

    // Second project with ONLY an image material and zero text notes -> must NOT create "文本素材".
    c.execute(
        "INSERT INTO project (id, name, summary, kv_json, storyline_template_kv_json, user_id, created_at, updated_at, deleted_at) VALUES (?1, '纯图像集', '', '[]', '[]', 'local', ?2, ?2, NULL)",
        rusqlite::params![BOOK_NO_NOTES, T0],
    )
    .unwrap();
    let generic_b2 = format!("system:generic-association:{BOOK_NO_NOTES}");
    c.execute(
        "INSERT INTO entity_relation_type (id, project_id, name, normalized_name, description, orientation, system_key, locked, source_role, target_role, created_at, updated_at) VALUES (?1, ?2, 'Generic association', 'generic association', '', 'directed', 'generic-association', 1, 'Source', 'Target', ?3, ?3)",
        rusqlite::params![generic_b2, BOOK_NO_NOTES, T0],
    )
    .unwrap();
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'image', 'image/png', ?3, ?4, 4, 3, ?5)",
        rusqlite::params![
            ASSET_B2,
            BOOK_NO_NOTES,
            IMAGE_BYTES.len() as i64,
            sha256_bytes(IMAGE_BYTES),
            T0
        ],
    )
    .unwrap();
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '独图', 'image', ?3, NULL, NULL, NULL, NULL, 0, ?4, ?4, NULL, NULL, 0)",
        rusqlite::params![IMAGE_B2, BOOK_NO_NOTES, ASSET_B2, T0],
    )
    .unwrap();
    drop(c);

    let before = source_tree_snapshot(&old.root);
    let expected = manifest::read(&old.db, BOOK).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported");
    };
    assert_eq!(source_tree_snapshot(&old.root), before);

    let lib = open(&root);
    let book_bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book = BookDocV3::load(
        BookId::parse(BOOK).unwrap(),
        random_device_peer(),
        std::slice::from_ref(&book_bytes),
    )
    .unwrap();
    let v = book.view();
    compare(&v, &expected, &lib);

    // 1. Image and PDF are in the built-in asset library, in folders of the
    // same names as the 0.1 folders, nested as they were (`kernel-v5.md` §13).
    let fid = |s: &str| AssetFolderId::parse(s).unwrap();
    let img_asset = v.asset(&AssetId::parse(ASSET).unwrap()).unwrap();
    assert_eq!(img_asset.name, "插图");
    assert_eq!(img_asset.folder, Some(fid(MF_ARCH)));
    let pdf_asset = v.asset(&AssetId::parse(ASSET_PDF).unwrap()).unwrap();
    assert_eq!(pdf_asset.name, "城防志.pdf");
    assert_eq!(pdf_asset.folder, Some(fid(FOLDER)));
    let folders: Vec<(String, String, Option<AssetFolderId>)> = v
        .asset_folders()
        .into_iter()
        .map(|f| (f.id.to_string(), f.name, f.parent))
        .collect();
    assert_eq!(folders.len(), 3, "{folders:?}");
    for want in [
        (MF_REF.to_string(), "参考图".to_string(), None),
        (MF_ARCH.to_string(), "建筑".to_string(), Some(fid(MF_REF))),
        (FOLDER.to_string(), "资料".to_string(), None),
    ] {
        assert!(folders.contains(&want), "{want:?} in {folders:?}");
    }

    // 2. Media-only folders do not become entries; note folders & notes live under "文本素材".
    assert!(v.entry(&eid(MF_REF)).is_none());
    assert!(v.entry(&eid(MF_ARCH)).is_none());
    let text_root = v
        .entries()
        .into_iter()
        .find(|e| e.parent.is_none() && e.title == "文本素材")
        .expect("文本素材 top-level folder");
    let note_folder = v.entry(&eid(FOLDER)).unwrap();
    assert_eq!(note_folder.parent.as_ref(), Some(&text_root.id));
    let note_entry = v.entry(&eid(NOTE)).unwrap();
    assert_eq!(note_entry.parent.as_ref(), Some(&eid(FOLDER)));

    // 3. Direct asset region comments survive on both kinds of file.
    let comments = v.comments();
    let c_img = comments
        .iter()
        .find(|c| c.id.as_str() == "region-1")
        .unwrap();
    assert_eq!(c_img.target, Some(EntityRef::new(EntityKind::Asset, ASSET)));
    assert_eq!(c_img.target_module, None);
    assert!(!c_img.target_missing);
    assert_eq!(
        c_img.part,
        Some(CommentPart::Region {
            region: MaterialRegion {
                page: None,
                x: 0.1,
                y: 0.2,
                w: 0.3,
                h: 0.4,
            }
        })
    );
    let c_pdf = comments
        .iter()
        .find(|c| c.id.as_str() == "region-pdf")
        .unwrap();
    assert_eq!(
        c_pdf.target,
        Some(EntityRef::new(EntityKind::Asset, ASSET_PDF))
    );
    assert_eq!(c_pdf.target_module, None);
    assert!(!c_pdf.target_missing);
    assert_eq!(
        c_pdf.part,
        Some(CommentPart::Region {
            region: MaterialRegion {
                page: Some(2),
                x: 0.2,
                y: 0.3,
                w: 0.4,
                h: 0.1,
            }
        })
    );
    assert!(
        v.relations_raw()
            .iter()
            .all(|r| r.id.as_str() != "rel-img-chapter")
    );
    assert!(
        v.relation_type(&RelationTypeId::parse(&generic).unwrap())
            .is_none()
    );
    let entry_to_entry = v
        .relations()
        .into_iter()
        .find(|r| r.relation_type.as_str() == "rd-import-type")
        .unwrap();
    assert_eq!(
        entry_to_entry.left,
        BTreeSet::from([eid(ELEMENT), eid(IDEA)])
    );
    assert_eq!(entry_to_entry.right, BTreeSet::from([eid(CHAPTER)]));
    assert_eq!(
        v.relations_raw()
            .iter()
            .filter(|r| r.relation_type.as_str() == "rd-import-type")
            .count(),
        1
    );
    assert_eq!(c_pdf.body.links[0].entry, eid(fixture::ELEMENT_OTHER));

    // 4. The prose link to IMAGE points at its file; the one to the image
    // without a file is plain text + receipt/summary record; NOTE's remains.
    let linking_doc_id = adapter::body_id(IDEA_LINKING, MOD_PROSE);
    let linking_bytes = lib
        .load_copy(&linking_doc_id.to_string())
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let linking_doc = ProseDoc::load(
        linking_doc_id.clone(),
        random_device_peer(),
        std::slice::from_ref(&linking_bytes),
    )
    .unwrap();
    let para = linking_doc.view().paragraphs().next().unwrap();
    assert_eq!(para.text(), "参见插图原件、缺图与待查笔记");
    let file_run = para.runs.iter().find(|r| r.text == "插图原件").unwrap();
    assert_eq!(file_run.marks.entities.len(), 1, "{:?}", para.runs);
    assert_eq!(file_run.marks.entities[0].kind, EntityKind::Asset);
    assert_eq!(file_run.marks.entities[0].target, ASSET);
    assert!(file_run.marks.entities[0].block.is_none());
    let unlinked_run = para.runs.iter().find(|r| r.text.contains("缺图")).unwrap();
    assert!(unlinked_run.marks.entities.is_empty());
    let linked_run = para.runs.iter().find(|r| r.text == "待查笔记").unwrap();
    assert_eq!(linked_run.marks.entities.len(), 1);
    assert_eq!(linked_run.marks.entities[0].target, NOTE);

    let book1_rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    for code in [
        "relation-image-end-dropped",
        "relation-pdf-end-dropped",
        "relation-comment-end-dropped",
        "relation-patch-end-dropped",
        "built-in-relation-type-dropped",
    ] {
        assert_eq!(book1_rec.notes.0.get(code), Some(&1), "{code}");
    }
    // The fixture already has one TODO edge under the built-in type.
    // This case adds a second one under its custom type.
    assert_eq!(book1_rec.notes.0.get("relation-todo-end-dropped"), Some(&2));
    assert_eq!(book1_rec.unlinked_asset_links.len(), 1);
    assert_eq!(book1_rec.unlinked_asset_links[0].material_id, IMAGE_NO_FILE);
    assert_eq!(book1_rec.unlinked_asset_links[0].material_title, "缺图");
    assert_eq!(book1_rec.unlinked_asset_links[0].text, "缺图");
    // No priority comes over (the 0.1 fixture has one comment with one).
    assert_eq!(
        book1_rec.notes.0.get("comment-priority-dropped"),
        Some(&1),
        "{:?}",
        book1_rec.notes
    );
    let summary_md = std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
    for label in [
        "图片的关系",
        "PDF 的关系",
        "批注的关系",
        "待办的关系",
        "补丁的关系",
    ] {
        assert!(summary_md.contains(label), "{label}");
    }
    assert!(summary_md.contains("缺图"));
    assert!(!summary_md.contains("两头都是条目的关系没有导入"));
    assert!(summary_md.contains("批注的优先级没有导入"));

    // 5. Project with zero text materials does NOT create a "文本素材" top-level entry.
    let book2_bytes = lib
        .load_copy(&format!("book:{BOOK_NO_NOTES}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book2 = BookDocV3::load(
        BookId::parse(BOOK_NO_NOTES).unwrap(),
        random_device_peer(),
        std::slice::from_ref(&book2_bytes),
    )
    .unwrap();
    assert_eq!(book2.view().assets().len(), 1);
    assert_eq!(book2.view().assets()[0].id.as_str(), ASSET_B2);
    assert_eq!(book2.view().assets()[0].folder, None, "at the top");
    assert!(book2.view().asset_folders().is_empty());
    assert!(
        !book2
            .view()
            .entries_raw()
            .iter()
            .any(|e| e.title == "文本素材"),
        "project without text materials must not create 文本素材"
    );
    lib.close().unwrap();
}

/// A 0.1 checklist TODO whose state disagrees with its line's tick imports
/// as the tick (`kernel-v5.md` §13): the comment is the line's shadow.
#[test]
fn a_checklist_todo_whose_state_disagrees_with_its_tick_imports_as_the_tick() {
    let note_doc = adapter::body_id(NOTE, MOD_PROSE);
    let todo = CommentId::for_projection(
        &ProjectionKind::NoteTask,
        &note_doc,
        &BlockId::parse("tp1").unwrap(),
    );
    // (0.1 status, line ticked) -> the imported status.
    for (status, ticked, want) in [
        ("resolved", false, CommentStatus::Open),
        ("open", true, CommentStatus::Resolved),
    ] {
        let old = fixture::build();
        let c = rusqlite::Connection::open(&old.db).unwrap();
        c.execute(
            "UPDATE comment SET status = ?2, resolved_at = CASE ?2 WHEN 'resolved' THEN ?3 ELSE NULL END WHERE id = ?1",
            rusqlite::params![NOTE_TODO, status, T1],
        )
        .unwrap();
        if ticked {
            let body = NOTE_JSON.replacen(
                r#""id":"ti1","checked":false"#,
                r#""id":"ti1","checked":true"#,
                1,
            );
            assert_ne!(body, NOTE_JSON);
            c.execute(
                "UPDATE library_item SET body_json = ?2 WHERE id = ?1",
                rusqlite::params![NOTE, body],
            )
            .unwrap();
        }
        drop(c);
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("library");
        let mut opts = options(&old);
        opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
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
        let book =
            BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
        let comment = book.view().comment(&todo).expect("the checklist comment");
        assert_eq!(comment.status, want, "0.1 {status}, ticked {ticked}");
        assert_eq!(
            comment.resolved_at.is_some(),
            want == CommentStatus::Resolved
        );
        let prose_bytes = lib
            .load_copy(&note_doc.to_string())
            .unwrap()
            .export(loro::ExportMode::Snapshot)
            .unwrap();
        let prose = ProseDoc::load(note_doc.clone(), random_device_peer(), &[prose_bytes]).unwrap();
        let line = prose.view().paragraphs().next().unwrap();
        assert_eq!(line.attrs.checked, ticked, "the tick is kept");
        let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
        assert_eq!(rec.notes.0.get("task-status-follows-tick"), Some(&1));
        assert_eq!(rec.task_status_changes.len(), 1);
        assert_eq!(rec.task_status_changes[0].comment_id, NOTE_TODO);
        assert_eq!(rec.task_status_changes[0].checked, ticked);
        assert_eq!(rec.material_descriptions_to_comments, 2);
        assert_eq!(rec.material_provenances_to_comments, 1);
        let summary_md =
            std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
        assert!(summary_md.contains("旧库里有 "), "{summary_md}");
        assert!(
            summary_md.contains("清单项不再单独链接旧版待办"),
            "{summary_md}"
        );
        assert!(
            summary_md.contains("清单项关联的待办状态与勾选不一致"),
            "{summary_md}"
        );
        assert!(
            summary_md.contains("按清单项勾选调整了状态的待办明细："),
            "{summary_md}"
        );
        assert!(summary_md.contains(NOTE_TODO), "{summary_md}");
        assert!(
            summary_md.contains("旧版素材上的 2 条说明、1 条出处已转为已解决的批注"),
            "{summary_md}"
        );
        assert!(!summary_md.contains("gpt-image-1"), "{summary_md}");
        assert!(!summary_md.contains("王胡与小D的记事"), "{summary_md}");
        lib.close().unwrap();
    }
}

#[test]
fn note_order_in_folder_and_cross_doc_checklist_ticks_stay_independent() {
    const NOTE_SECOND: &str = "01900000-0000-7000-8000-0000000000f9";
    let old = fixture::build();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    let note_first_body = r#"{"type":"doc","content":[{"type":"taskList","attrs":{"id":"tl"},"content":[{"type":"taskItem","attrs":{"id":"shared-ti","checked":true,"todoId":"01900000-0000-7000-8000-000000000062"},"content":[{"type":"paragraph","attrs":{"id":"shared-tp"},"content":[{"type":"text","text":"甲篇已勾"}]}]}]}]}"#;
    let note_second_body = r#"{"type":"doc","content":[{"type":"taskList","attrs":{"id":"tl"},"content":[{"type":"taskItem","attrs":{"id":"shared-ti","checked":false},"content":[{"type":"paragraph","attrs":{"id":"shared-tp"},"content":[{"type":"text","text":"乙篇未勾"}]}]},{"type":"taskItem","attrs":{"checked":true},"content":[{"type":"paragraph","content":[{"type":"text","text":"无段落号已勾"}]}]}]}]}"#;
    c.execute(
        "UPDATE library_item SET body_json = ?2, order_key = 10 WHERE id = ?1",
        rusqlite::params![NOTE, note_first_body],
    )
    .unwrap();
    // Inserted after NOTE and with a larger UUID, but a smaller order_key (-5 < 10).
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '先读札记', 'text', NULL, NULL, ?3, NULL, NULL, -5, ?4, ?4, NULL, ?5, 0)",
        rusqlite::params![NOTE_SECOND, BOOK, note_second_body, T0, FOLDER],
    )
    .unwrap();
    drop(c);

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();

    let children: Vec<_> = view
        .children_of(Some(&eid(FOLDER)))
        .into_iter()
        .map(|e| e.id.to_string())
        .collect();
    assert_eq!(children, vec![NOTE_SECOND.to_string(), NOTE.to_string()]);

    let first_doc = adapter::body_id(NOTE, MOD_PROSE);
    let second_doc = adapter::body_id(NOTE_SECOND, MOD_PROSE);
    let first_comment = view
        .comment(&CommentId::for_projection(
            &ProjectionKind::NoteTask,
            &first_doc,
            &BlockId::parse("shared-tp").unwrap(),
        ))
        .expect("NOTE shared-tp task comment");
    assert_eq!(first_comment.status, CommentStatus::Resolved);

    let second_comment = view
        .comment(&CommentId::for_projection(
            &ProjectionKind::NoteTask,
            &second_doc,
            &BlockId::parse("shared-tp").unwrap(),
        ))
        .expect("NOTE_SECOND shared-tp task comment");
    assert_eq!(second_comment.status, CommentStatus::Open);

    let second_prose = load_prose(&lib, &second_doc);
    let generated_block = second_prose
        .view()
        .blocks()
        .get(1)
        .and_then(|b| b.id.clone())
        .expect("repaired block id for second task item");
    let unlinked_generated = view
        .comment(&CommentId::for_projection(
            &ProjectionKind::NoteTask,
            &second_doc,
            &generated_block,
        ))
        .expect("projected comment for task item without authored paragraph id");
    assert_eq!(unlinked_generated.status, CommentStatus::Resolved);
    assert_eq!(unlinked_generated.body.text, "无段落号已勾");
    lib.close().unwrap();
}

#[test]
fn merged_duplicate_files_rebuild_second_folder_retarget_all_references_and_report_cleanly() {
    use dr_doc::prose::EmbedView;
    use dr_import_v1::receipt::MaterialDropped;

    const MF_FIRST: &str = "01900000-0000-7000-8000-00000000008a";
    const MF_SECOND: &str = "01900000-0000-7000-8000-00000000008b";
    const MF_MISSING: &str = "01900000-0000-7000-8000-00000000008c";
    const MF_EMPTY: &str = "01900000-0000-7000-8000-00000000008d";
    const IMAGE_DUP: &str = "01900000-0000-7000-8000-0000000000f3";
    const IMAGE_MISSING: &str = "01900000-0000-7000-8000-0000000000f4";
    const ASSET_DUP: &str = "01900000-0000-7000-8000-0000000000ab";

    let old = fixture::build();
    let dup_dir = old.root.join("assets").join(BOOK).join(ASSET_DUP);
    std::fs::create_dir_all(&dup_dir).unwrap();
    std::fs::write(dup_dir.join("source.png"), IMAGE_BYTES).unwrap();

    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.pragma_update(None, "foreign_keys", false).unwrap();
    for (fid, name) in [
        (MF_FIRST, "甲夹"),
        (MF_SECOND, "乙夹"),
        (MF_MISSING, "缺件夹"),
        (MF_EMPTY, "真空夹"),
    ] {
        c.execute(
            "INSERT INTO material_folder (id, project_id, name, parent_folder_id, created_at, updated_at) VALUES (?1, ?2, ?3, NULL, ?4, ?4)",
            rusqlite::params![fid, BOOK, name, T0],
        )
        .unwrap();
    }
    let multiline_notes = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"第一行说明"}]},{"type":"paragraph","content":[{"type":"text","text":"- 第二行带短横线"}]}]}"#;
    c.execute(
        "UPDATE library_item SET folder_id = ?2, notes_json = ?3 WHERE id = ?1",
        rusqlite::params![IMAGE, MF_FIRST, multiline_notes],
    )
    .unwrap();
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'image', 'image/png', ?3, ?4, 4, 3, ?5)",
        rusqlite::params![
            ASSET_DUP,
            BOOK,
            IMAGE_BYTES.len() as i64,
            common::sha256_bytes(IMAGE_BYTES),
            T0
        ],
    )
    .unwrap();
    let dup_dir = old.root.join("assets").join(BOOK).join(ASSET_DUP);
    std::fs::create_dir_all(&dup_dir).unwrap();
    std::fs::write(dup_dir.join("source.png"), IMAGE_BYTES).unwrap();
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '同图副本', 'image', ?3, NULL, NULL, ?6, NULL, 2, ?4, ?4, NULL, ?5, 0)",
        rusqlite::params![
            IMAGE_DUP,
            BOOK,
            ASSET_DUP,
            T0,
            MF_SECOND,
            r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"副本上的说明"}]}]}"#
        ],
    )
    .unwrap();
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '缺件图', 'image', '01900000-0000-7000-8000-0000000000ad', NULL, NULL, ?5, NULL, 3, ?3, ?3, NULL, ?4, 0)",
        rusqlite::params![IMAGE_MISSING, BOOK, T0, MF_MISSING, multiline_notes],
    )
    .unwrap();

    let generic = format!("system:generic-association:{BOOK}");
    for (rid, mid_str) in [
        ("rel-dup-img", IMAGE_DUP),
        ("rel-missing-img", IMAGE_MISSING),
    ] {
        c.execute(
            "INSERT INTO entity_relation (id, project_id, from_kind, from_id, to_kind, to_id, relation_type_id, created_at, updated_at) VALUES (?1, ?2, 'library_item', ?3, 'node', ?4, ?5, ?6, ?6)",
            rusqlite::params![rid, BOOK, mid_str, CHAPTER, generic, T0],
        )
        .unwrap();
    }
    let cbody = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"图上批注"}]}]}"#;
    for (cid, mid_str) in [
        ("com-dup-img", IMAGE_DUP),
        ("com-missing-img", IMAGE_MISSING),
    ] {
        c.execute(
            "INSERT INTO comment (id, project_id, kind, target_kind, target_id, target_block_id, anchor_json, author_kind, author_id, author_name, body_json, status, priority, source, metadata_json, target_block_ids_json, resolved_at, created_at, updated_at) VALUES (?1, ?2, 'note', 'library_item', ?3, NULL, '{\"region\":{\"v\":1,\"x\":0.2,\"y\":0.2,\"w\":0.3,\"h\":0.3}}', 'user', NULL, NULL, ?4, 'open', NULL, 'manual', NULL, '[]', NULL, ?5, ?5)",
            rusqlite::params![cid, BOOK, mid_str, cbody, T1],
        )
        .unwrap();
    }
    let idea_prose = format!(
        r#"{{"type":"doc","content":[{{"type":"paragraph","attrs":{{"id":"ip1"}},"content":[{{"type":"text","text":"看"}},{{"type":"text","text":"同图副本","marks":[{{"type":"entityLink","attrs":{{"targetKind":"library_item","targetId":"{IMAGE_DUP}"}}}}]}}]}},{{"type":"materialEmbed","attrs":{{"id":"emb-by-item","libraryItemId":"{IMAGE_DUP}"}}}},{{"type":"materialEmbed","attrs":{{"id":"emb-by-asset","assetId":"{ASSET_DUP}"}}}}]}}"#
    );
    c.execute(
        "UPDATE node_content SET content_json = ?2 WHERE node_id = ?1",
        rusqlite::params![IDEA, idea_prose],
    )
    .unwrap();
    drop(c);

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported");
    };
    let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    assert_eq!(rec.assets_copied, 1, "identical bytes copied once");

    let lib = open(&root);
    assert_eq!(lib.assets_of_book(BOOK).unwrap().len(), 1);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    assert_eq!(view.assets().len(), 1);
    assert_eq!(view.assets()[0].id.as_str(), ASSET);

    // Second folder (MF_SECOND) is rebuilt empty in asset_folders alongside MF_FIRST.
    let folder_ids: BTreeSet<String> = view
        .asset_folders()
        .into_iter()
        .map(|f| f.id.to_string())
        .collect();
    assert!(folder_ids.contains(MF_FIRST), "{folder_ids:?}");
    assert!(folder_ids.contains(MF_SECOND), "{folder_ids:?}");
    assert!(!folder_ids.contains(MF_MISSING), "{folder_ids:?}");
    assert!(!folder_ids.contains(MF_EMPTY), "{folder_ids:?}");

    // Comment, relation, prose entityLink, and both prose embeds point to kept ASSET.
    let dup_comment = view
        .comment(&CommentId::parse("com-dup-img").unwrap())
        .expect("comment on merged duplicate material");
    assert_eq!(
        dup_comment.target,
        Some(dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET))
    );
    assert!(!dup_comment.target_missing);

    assert!(
        view.relations_raw()
            .iter()
            .all(|r| r.id.as_str() != "rel-dup-img")
    );

    let idea_doc = load_prose(&lib, &adapter::body_id(IDEA, MOD_PROSE));
    let link_run = idea_doc
        .view()
        .paragraphs()
        .next()
        .unwrap()
        .runs
        .into_iter()
        .find(|r| r.text == "同图副本")
        .unwrap();
    assert_eq!(link_run.marks.entities.len(), 1);
    assert_eq!(link_run.marks.entities[0].kind, EntityKind::Asset);
    assert_eq!(link_run.marks.entities[0].target, ASSET);
    for emb_id in ["emb-by-item", "emb-by-asset"] {
        let Some(EmbedView::Asset { asset, .. }) =
            idea_doc.view().embed(&EmbedId::parse(emb_id).unwrap())
        else {
            panic!("missing asset embed {emb_id}");
        };
        assert_eq!(asset, Some(AssetId::parse(ASSET).unwrap()), "{emb_id}");
    }

    // Missing-file material lists its description, relation and comment; folder wording & multiline safety.
    assert!(
        rec.materials_dropped.iter().any(|d| matches!(
            d,
            MaterialDropped::WithoutFile {
                material_id,
                description: Some(desc),
                relations,
                comments,
                ..
            } if material_id == IMAGE_MISSING
                && desc == "第一行说明\n- 第二行带短横线"
                && relations == &vec!["rel-missing-img".to_string()]
                && comments == &vec!["com-missing-img".to_string()]
        )),
        "{:?}",
        rec.materials_dropped
    );
    // Both merged duplicate materials attach their own resolved description comment to kept ASSET.
    let book_id = BookId::parse(BOOK).unwrap();
    for (mid_str, want_desc) in [
        (IMAGE, "第一行说明\n- 第二行带短横线"),
        (IMAGE_DUP, "副本上的说明"),
    ] {
        let cid = dr_import_v1::book::material_comment_id(&book_id, mid_str, "description");
        let c = view
            .comment(&cid)
            .expect("merged material description comment");
        assert_eq!(
            c.target,
            Some(dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET))
        );
        assert_eq!(c.target_module, None);
        assert_eq!(c.part, None);
        assert_eq!(c.status, CommentStatus::Resolved);
        assert_eq!(c.origin, CommentOrigin::Manual);
        assert_eq!(c.body.text, want_desc);
    }
    assert!(
        view.comment(&dr_import_v1::book::material_comment_id(
            &book_id,
            IMAGE_MISSING,
            "description"
        ))
        .is_none(),
        "missing-file material must not emit an unlocated comment"
    );
    assert!(
        rec.materials_dropped.iter().any(|d| matches!(
            d,
            MaterialDropped::UnimportedFolder { folder_id, name }
                if folder_id == MF_MISSING && name == "缺件夹"
        )),
        "{:?}",
        rec.materials_dropped
    );
    assert!(
        rec.materials_dropped.iter().any(|d| matches!(
            d,
            MaterialDropped::EmptyFolder { folder_id, name }
                if folder_id == MF_EMPTY && name == "真空夹"
        )),
        "{:?}",
        rec.materials_dropped
    );

    let summary_md = std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
    assert!(
        summary_md.contains("1 条关系（`rel-missing-img`）、1 条批注（`com-missing-img`）"),
        "{summary_md}"
    );
    assert!(
        summary_md.contains("里面的素材都没有带过来的素材夹「缺件夹」"),
        "{summary_md}"
    );
    assert!(summary_md.contains("空的素材夹「真空夹」"), "{summary_md}");
    let dropped_pos = summary_md.find("旧版素材里没有带过来的：").unwrap();
    let merged_pos = summary_md.find("合并为同一个文件的旧版素材：").unwrap();
    let same_file_pos = summary_md.find("同图副本").unwrap();
    assert!(
        dropped_pos < merged_pos && merged_pos < same_file_pos,
        "{summary_md}"
    );
    assert!(
        !summary_md
            .lines()
            .any(|l| l.starts_with("- 第二行带短横线")),
        "multiline description must not split markdown list: {summary_md}"
    );
    assert!(
        summary_md.contains("说明「第一行说明 ↵ - 第二行带短横线」"),
        "{summary_md}"
    );
    assert!(!summary_md.contains("副本上的说明"), "{summary_md}");
    lib.close().unwrap();
}

#[test]
fn material_descriptions_and_provenance_become_resolved_manual_comments_hidden_from_open_filter() {
    const PDF_ITEM: &str = "01900000-0000-7000-8000-0000000000f5";
    const PDF_ASSET: &str = "01900000-0000-7000-8000-0000000000ac";
    const DUP_ITEM: &str = "01900000-0000-7000-8000-0000000000f6";
    const DUP_ASSET: &str = "01900000-0000-7000-8000-0000000000ae";
    const BLANK_NOTE: &str = "01900000-0000-7000-8000-0000000000f7";
    const PDF_BYTES: &[u8] = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n1 0 obj<<>>endobj\n%%EOF\n";
    const MAT_TS: &str = "2025-03-04T05:06:07.000Z";

    let old = fixture::build();
    for (aid, ext, bytes) in [
        (PDF_ASSET, "source.pdf", PDF_BYTES),
        (DUP_ASSET, "source.png", IMAGE_BYTES),
    ] {
        let dir = old.root.join("assets").join(BOOK).join(aid);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(ext), bytes).unwrap();
    }

    let c = rusqlite::Connection::open(&old.db).unwrap();
    let doc_text = |s: &str| {
        serde_json::json!({
            "type": "doc",
            "content": [{"type": "paragraph", "content": [{"type": "text", "text": s}]}]
        })
        .to_string()
    };
    c.execute(
        "UPDATE library_item SET updated_at = ?2 WHERE id = ?1",
        rusqlite::params![IMAGE, MAT_TS],
    )
    .unwrap();
    // 1. PDF material with a description.
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'pdf', 'application/pdf', ?3, ?4, NULL, NULL, ?5)",
        rusqlite::params![
            PDF_ASSET,
            BOOK,
            PDF_BYTES.len() as i64,
            common::sha256_bytes(PDF_BYTES),
            T0
        ],
    )
    .unwrap();
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '县志摘抄.pdf', 'pdf', ?3, NULL, NULL, ?4, NULL, 2, ?5, ?6, NULL, ?7, 0)",
        rusqlite::params![
            PDF_ITEM,
            BOOK,
            PDF_ASSET,
            doc_text("绍兴府城防旧档"),
            T0,
            MAT_TS,
            FOLDER
        ],
    )
    .unwrap();
    // 2. Duplicate-byte image material with its own description AND former-portrait provenance,
    //    plus an unparseable `updated_at` to exercise fallback to import time.
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'image', 'image/png', ?3, ?4, 4, 3, ?5)",
        rusqlite::params![
            DUP_ASSET,
            BOOK,
            IMAGE_BYTES.len() as i64,
            common::sha256_bytes(IMAGE_BYTES),
            T0
        ],
    )
    .unwrap();
    let portrait_prov = format!(
        r#"{{"v":1,"origin":"element-portrait","elementId":"{ELEMENT}","replacedAt":"2025-04-01T09:00:00.000Z"}}"#
    );
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '旧立绘备份', 'image', ?3, NULL, NULL, ?4, NULL, 3, ?5, '', ?6, NULL, 0)",
        rusqlite::params![
            DUP_ITEM,
            BOOK,
            DUP_ASSET,
            doc_text("换下前的草稿立绘"),
            T0,
            portrait_prov
        ],
    )
    .unwrap();
    // 3. Text note with empty/whitespace description must NOT create a comment.
    c.execute(
        "INSERT INTO library_item (id, project_id, title, kind, asset_id, external_url, body_json, notes_json, preview_image_url, order_key, created_at, updated_at, provenance_json, folder_id, task_todos) VALUES (?1, ?2, '空说明札记', 'text', NULL, NULL, ?3, ?4, NULL, 4, ?5, ?5, NULL, ?6, 0)",
        rusqlite::params![
            BLANK_NOTE,
            BOOK,
            doc_text("正文内容"),
            doc_text("   "),
            T0,
            FOLDER
        ],
    )
    .unwrap();
    drop(c);

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let mut opts = options(&old);
    opts.accept = dr_import_v1::gate::Accept::EVERYTHING;
    let (outcome, _) = run::import(&old.db, &root, &opts).unwrap();
    let Outcome::Imported(receipt) = outcome else {
        panic!("expected imported");
    };
    let rec = receipt.books.iter().find(|b| b.book_id == BOOK).unwrap();
    // Descriptions: IMAGE + NOTE + PDF_ITEM + DUP_ITEM = 4 (BLANK_NOTE ignored).
    // Provenances: IMAGE (generated) + DUP_ITEM (element-portrait) = 2.
    assert_eq!(rec.material_descriptions_to_comments, 4);
    assert_eq!(rec.material_provenances_to_comments, 2);

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book_id = BookId::parse(BOOK).unwrap();
    let book = BookDocV3::load(book_id.clone(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();

    let want_mat_ts = dr_import_v1::time::parse_iso(MAT_TS).unwrap();
    let want_import_ts = dr_model::Timestamp(receipt.started_ms / 1000);
    let check_comment = |mid_str: &str,
                         slot: &str,
                         want_target: dr_model::shared::EntityRef,
                         want_body: &str,
                         want_ts: dr_model::Timestamp|
     -> CommentId {
        let cid = dr_import_v1::book::material_comment_id(&book_id, mid_str, slot);
        let c = view
            .comment(&cid)
            .unwrap_or_else(|| panic!("missing {mid_str}:{slot}"));
        assert_eq!(c.target, Some(want_target));
        assert_eq!(c.target_module, None);
        assert_eq!(c.part, None);
        assert!(!c.target_missing);
        assert_eq!(c.status, CommentStatus::Resolved);
        assert_eq!(c.origin, CommentOrigin::Manual);
        assert_eq!(c.author_kind, CommentAuthorKind::User);
        assert_eq!(c.source, CommentSource::Manual);
        assert_eq!(c.metadata, None);
        assert_eq!(c.body.text, want_body);
        assert_eq!(c.created_at, Some(want_ts));
        assert_eq!(c.updated_at, Some(want_ts));
        assert_eq!(c.resolved_at, Some(want_ts));
        cid
    };

    // Generated image: description + readable provenance both on ASSET.
    let c_img_desc = check_comment(
        IMAGE,
        "description",
        dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET),
        "未庄的土谷祠",
        want_mat_ts,
    );
    let c_img_prov = check_comment(
        IMAGE,
        "provenance",
        dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET),
        "模型：gpt-image-1\n主体：未庄的土谷祠\n风格：水墨淡彩\n附加提示词：不要现代器物\n生成对象：阿Q\n生成时间：2025-01-02T03:04:05.000Z",
        want_mat_ts,
    );
    // PDF: description on PDF_ASSET.
    let c_pdf_desc = check_comment(
        PDF_ITEM,
        "description",
        dr_model::shared::EntityRef::new(EntityKind::Asset, PDF_ASSET),
        "绍兴府城防旧档",
        want_mat_ts,
    );
    // Text note: description on whole Entry(NOTE), without module.
    let note_ts = dr_import_v1::time::parse_iso(T0).unwrap();
    let c_note_desc = check_comment(
        NOTE,
        "description",
        dr_model::shared::EntityRef::new(EntityKind::Entry, NOTE),
        "王胡与小D的记事",
        note_ts,
    );
    // Duplicate-byte image merged into ASSET: its own description and former-portrait provenance
    // also attach to kept ASSET, with fallback to import timestamp.
    let c_dup_desc = check_comment(
        DUP_ITEM,
        "description",
        dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET),
        "换下前的草稿立绘",
        want_import_ts,
    );
    let c_dup_prov = check_comment(
        DUP_ITEM,
        "provenance",
        dr_model::shared::EntityRef::new(EntityKind::Asset, ASSET),
        "原为「阿Q」的立绘\n换下时间：2025-04-01T09:00:00.000Z",
        want_import_ts,
    );
    // Blank description creates no comment.
    assert!(
        view.comment(&dr_import_v1::book::material_comment_id(
            &book_id,
            BLANK_NOTE,
            "description"
        ))
        .is_none()
    );

    // Filtering by unresolved ("open"), as the review panel's default filter does,
    // excludes every imported material description and provenance comment.
    let open_ids: BTreeSet<CommentId> = view
        .comments()
        .into_iter()
        .filter(|c| c.status == CommentStatus::Open)
        .map(|c| c.id)
        .collect();
    for cid in [
        &c_img_desc,
        &c_img_prov,
        &c_pdf_desc,
        &c_note_desc,
        &c_dup_desc,
        &c_dup_prov,
    ] {
        assert!(
            !open_ids.contains(cid),
            "{cid} must be hidden when filtering open"
        );
    }

    // Raw JSON remains in import_original; summary.md lists counts only.
    for (mid_str, field) in [
        (IMAGE, "description"),
        (IMAGE, "provenance"),
        (PDF_ITEM, "description"),
        (NOTE, "description"),
        (DUP_ITEM, "description"),
        (DUP_ITEM, "provenance"),
    ] {
        assert!(
            receipt
                .originals
                .iter()
                .any(|(col, id, f, _)| col == "materials" && id == mid_str && f == field),
            "missing import_original for {mid_str}:{field}"
        );
    }
    let summary_md = std::fs::read_to_string(root.join("import-v1").join("summary.md")).unwrap();
    assert!(
        summary_md.contains("旧版素材上的 4 条说明、2 条出处已转为已解决的批注"),
        "{summary_md}"
    );
    for raw_text in [
        "绍兴府城防旧档",
        "王胡与小D的记事",
        "换下前的草稿立绘",
        "gpt-image-1",
    ] {
        assert!(
            !summary_md.contains(raw_text),
            "{raw_text} leaked into {summary_md}"
        );
    }
    lib.close().unwrap();
}

/// A portrait 0.1 left without a name takes its element's name (the author,
/// 2026-12-04, r1204b A), as the built-in sample's do; one that has a name
/// (its material's title) keeps it; no other file changes; the source is
/// not touched.
#[test]
fn a_portrait_without_a_name_is_named_after_its_element() {
    const PORTRAIT: &str = "01900000-0000-7000-8000-0000000000b1";
    const PORTRAIT_BYTES: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic portrait of A-Q";

    let old = fixture::build();
    let dir = old.root.join("assets").join(BOOK).join(PORTRAIT);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("source.png"), PORTRAIT_BYTES).unwrap();
    let c = rusqlite::Connection::open(&old.db).unwrap();
    c.execute(
        "INSERT INTO project_asset (id, project_id, kind, source_mime, source_size_bytes, source_sha256, width, height, created_at) VALUES (?1, ?2, 'image', 'image/png', ?3, ?4, 4, 3, ?5)",
        rusqlite::params![
            PORTRAIT,
            BOOK,
            PORTRAIT_BYTES.len() as i64,
            sha256_bytes(PORTRAIT_BYTES),
            T0
        ],
    )
    .unwrap();
    // 阿Q's portrait is a file with no material (no name in 0.1); 未庄's is
    // the image material 「插图」's file.
    c.execute(
        "UPDATE element SET portrait_asset_id = ?1 WHERE id = ?2",
        rusqlite::params![PORTRAIT, ELEMENT],
    )
    .unwrap();
    c.execute(
        "UPDATE element SET portrait_asset_id = ?1 WHERE id = ?2",
        rusqlite::params![ASSET, fixture::ELEMENT_OTHER],
    )
    .unwrap();
    // Every file's material title in 0.1 (the first by order), which names
    // it as before.
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    let mut rows = c
        .prepare("SELECT asset_id, title FROM library_item WHERE project_id = ?1 AND asset_id IS NOT NULL AND title <> '' ORDER BY order_key, id")
        .unwrap();
    for row in rows
        .query_map([BOOK], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap()
    {
        let (asset, title) = row.unwrap();
        titles.entry(asset).or_insert(title);
    }
    drop(rows);
    drop(c);
    let before = source_tree_snapshot(&old.root);

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("library");
    let (outcome, _) = run::import(&old.db, &root, &options(&old)).unwrap();
    assert!(matches!(outcome, Outcome::Imported(_)));
    assert_eq!(
        source_tree_snapshot(&old.root),
        before,
        "the source is untouched"
    );

    let lib = open(&root);
    let bytes = lib
        .load_copy(&format!("book:{BOOK}"))
        .unwrap()
        .export(loro::ExportMode::Snapshot)
        .unwrap();
    let book =
        BookDocV3::load(BookId::parse(BOOK).unwrap(), random_device_peer(), &[bytes]).unwrap();
    let view = book.view();
    let q = view.entry(&eid(ELEMENT)).unwrap();
    let village = view.entry(&eid(fixture::ELEMENT_OTHER)).unwrap();
    assert_eq!(text(&q, "portrait").as_deref(), Some(PORTRAIT));
    assert_eq!(text(&village, "portrait").as_deref(), Some(ASSET));
    let names: BTreeMap<String, (String, Option<AssetFolderId>)> = view
        .assets()
        .into_iter()
        .map(|a| (a.id.to_string(), (a.name, a.folder)))
        .collect();
    assert_eq!(names[PORTRAIT], ("阿Q".to_string(), None), "at the top");
    assert_eq!(names[ASSET].0, "插图", "a portrait with a name keeps it");
    // Every other file: its material's title, as before.
    assert!(names.len() > 1);
    for (id, (name, _)) in names.iter().filter(|(id, _)| *id != PORTRAIT) {
        assert_eq!(name, titles.get(id).map_or("", String::as_str), "{id}");
    }
    assert!(
        lib.asset(PORTRAIT, dr_store::asset::Variant::Source)
            .unwrap()
            .is_some()
    );
    lib.close().unwrap();
}

/// The outermost entries of the book sequence that carry book prose (the
/// chapters; one living under an entry with book prose of its own is part of
/// it). The App numbers nothing.
fn outermost_with_prose<'a>(seq: Vec<dr_doc::v3::FlatEntry<'a>>) -> Vec<dr_doc::v3::FlatEntry<'a>> {
    let mut inside: Option<u32> = None;
    seq.into_iter()
        .filter(|e| {
            if inside.is_some_and(|d| e.depth <= d) {
                inside = None;
            }
            let outer = inside.is_none() && !e.prose.is_empty();
            if outer {
                inside = Some(e.depth);
            }
            outer
        })
        .collect()
}
