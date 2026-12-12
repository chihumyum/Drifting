//! Imported Skills in dr-doc (`skills.md` §3, §7): the library document
//! keeps one whole Skill when two devices change it, refuses an update whose
//! Skill this build cannot read, and a book's `project.skills_off` merges two
//! devices switching different Skills.

use dr_doc::DocError;
use dr_doc::skill::{SkillDoc, SkillInfo, genesis};
use dr_doc::v3::BookDocV3;
use dr_model::id::{BookId, SkillId};
use dr_model::skill::{SkillFile, SkillValue};
use dr_model::{Origin, Timestamp};
use loro::VersionVector;

fn skill(name: &str) -> SkillValue {
    SkillValue {
        name: name.into(),
        description: "改稿时去掉套话。".into(),
        body: "少用排比。\n".into(),
        files: vec![SkillFile {
            path: "references/words.md".into(),
            text: "套话清单".into(),
        }],
        left_out: vec!["scripts/check.py".into()],
    }
}

fn info(ms: i64, removed: Option<i64>) -> SkillInfo {
    SkillInfo {
        created_at: Timestamp(1),
        updated_at: Timestamp(ms),
        removed_at: removed.map(Timestamp),
    }
}

fn save(doc: &mut SkillDoc, info: SkillInfo, value: &SkillValue) {
    let (r, _) = doc.edit(Origin::User, |t| {
        t.save(&info, value)
            .map_err(|_| DocError::NotInProfile("save"))
    });
    r.unwrap();
}

fn sync(from: &SkillDoc, to: &mut SkillDoc) {
    let bytes = from
        .export_updates_since(&VersionVector::default())
        .unwrap();
    to.import(&bytes, Origin::Sync).unwrap();
}

#[test]
fn two_devices_keep_one_whole_skill_and_a_removal_travels() {
    let id = SkillId::new_v7();
    assert_eq!(genesis(&id), genesis(&id), "genesis is deterministic");
    let mut a = SkillDoc::create(id.clone(), 11).unwrap();
    let mut b = SkillDoc::create(id.clone(), 22).unwrap();
    assert!(a.view().info().is_none(), "nothing saved yet");
    save(&mut a, info(1, None), &skill("去 AI 味"));
    sync(&a, &mut b);
    assert_eq!(b.view().value().unwrap(), skill("去 AI 味"));

    // A renames, B edits the body, at once: one of the two, whole.
    let renamed = skill("去套话");
    let mut rewritten = skill("去 AI 味");
    rewritten.body = "多用短句。\n".into();
    save(&mut a, info(2, None), &renamed);
    save(&mut b, info(3, None), &rewritten);
    sync(&a, &mut b);
    sync(&b, &mut a);
    let (got_a, got_b) = (a.view().value().unwrap(), b.view().value().unwrap());
    assert_eq!(got_a, got_b);
    assert!(got_a == renamed || got_a == rewritten, "{got_a:?}");

    // Removing keeps the value; the other device sees it removed, and a
    // restore brings it back as it was.
    let kept = got_a.clone();
    save(&mut a, info(4, Some(4)), &kept);
    sync(&a, &mut b);
    assert_eq!(b.view().info().unwrap().removed_at, Some(Timestamp(4)));
    assert_eq!(b.view().value().unwrap(), kept);
    save(&mut b, info(5, None), &kept);
    sync(&b, &mut a);
    assert_eq!(a.view().info().unwrap().removed_at, None);
}

#[test]
fn an_update_carrying_what_is_not_a_skill_is_refused() {
    let id = SkillId::new_v7();
    let mut doc = SkillDoc::create(id.clone(), 11).unwrap();
    let mut nameless = skill("x");
    nameless.name = " ".into();
    let (r, c) = doc.edit(Origin::User, |t| {
        t.save(&info(1, None), &nameless)
            .map_err(|_| DocError::NotInProfile("save"))
    });
    assert!(r.is_err());
    assert!(c.is_none(), "nothing written");

    save(&mut doc, info(1, None), &skill("去 AI 味"));
    // A damaged peer forges a record whose path leaves the folder.
    let forged = loro::LoroDoc::new();
    forged.import(&doc.export_snapshot().unwrap()).unwrap();
    forged.set_peer_id(44).unwrap();
    let mut bad = skill("去 AI 味");
    bad.left_out = vec!["../../etc/passwd".into()];
    let record: std::collections::HashMap<String, loro::LoroValue> = [
        (
            "info".to_owned(),
            loro::LoroValue::from(std::collections::HashMap::<String, loro::LoroValue>::new()),
        ),
        (
            "value".to_owned(),
            loro::LoroValue::from(serde_json::to_string(&bad).unwrap()),
        ),
    ]
    .into_iter()
    .collect();
    forged
        .get_map("payload")
        .insert("record", loro::LoroValue::from(record))
        .unwrap();
    forged.commit();
    let bytes = forged
        .export(loro::ExportMode::updates(&doc.version()))
        .unwrap();
    assert!(doc.import(&bytes, Origin::Sync).is_err());
    assert_eq!(doc.view().value().unwrap(), skill("去 AI 味"));

    // An update addressed to another Skill's document is refused too.
    let other = SkillDoc::create(SkillId::new_v7(), 55).unwrap();
    let bytes = other
        .export_updates_since(&VersionVector::default())
        .unwrap();
    assert!(doc.import(&bytes, Origin::Sync).is_err());
}

#[test]
fn a_books_switches_merge_across_devices() {
    let book = BookId::new_v7();
    let (one, two, three) = (SkillId::new_v7(), SkillId::new_v7(), SkillId::new_v7());
    let mut a = BookDocV3::create(book.clone(), 7).unwrap();
    let mut b = BookDocV3::create(book, 8).unwrap();
    assert!(
        a.view().skills_off().is_empty(),
        "a new book has every Skill on"
    );
    let (r, _) = a.edit(Origin::User, |t| {
        t.project().skill_on(&three, false)?;
        Ok(())
    });
    r.unwrap();
    let bytes = a.export_updates_since(&VersionVector::default()).unwrap();
    b.import(&bytes, Origin::Sync).unwrap();

    // A turns one off and three back on, B turns two off, at once.
    let (r, _) = a.edit(Origin::User, |t| {
        t.project().skill_on(&one, false)?.skill_on(&three, true)?;
        Ok(())
    });
    r.unwrap();
    let (r, _) = b.edit(Origin::User, |t| {
        t.project().skill_on(&two, false)?;
        Ok(())
    });
    r.unwrap();
    let to_b = a.export_updates_since(&b.version()).unwrap();
    let to_a = b.export_updates_since(&a.version()).unwrap();
    b.import(&to_b, Origin::Sync).unwrap();
    a.import(&to_a, Origin::Sync).unwrap();
    let want: std::collections::BTreeSet<SkillId> = [one, two].into_iter().collect();
    assert_eq!(a.view().skills_off(), want);
    assert_eq!(b.view().skills_off(), want);
}
