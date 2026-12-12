//! Imported Skills end to end (`skills.md` §2, §3, §7): importing a folder
//! or a `.zip`, what is refused, the same-name flows, unique names, removing
//! and restoring, exporting, and the switch a book keeps. Every Skill here is
//! synthetic, written into a temporary folder by the test itself.

mod common;
use common::*;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use dr_workspace::Actor;
use serde_json::{Value, json};

const SKILL_MD: &str = "---\nname: 去 AI 味\ndescription: >\n  改稿时去掉套话、\n  排比和空洞的总结。\n---\n# 去 AI 味\n\n少用排比。\n";

/// A folder `name` under `dir` holding `files`.
fn folder(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let root = dir.join(name);
    for (path, bytes) in files {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// A `.zip` `name` under `dir` holding `files`.
fn zip_file(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn import(e: &Env, path: &Path) -> Value {
    e.out("skill.import", json!({"path": path}))
}

fn import_as(e: &Env, path: &Path, on_same_name: &str) -> Value {
    e.out(
        "skill.import",
        json!({"path": path, "on_same_name": on_same_name}),
    )
}

fn imported_id(outcome: &Value) -> String {
    assert_eq!(outcome["outcome"], "imported", "{outcome}");
    outcome["skill"]["id"].as_str().unwrap().to_owned()
}

fn names(e: &Env) -> Vec<Value> {
    field(&e.out("skill.list", json!({})), "name")
}

fn the_skill(dir: &Path) -> PathBuf {
    folder(
        dir,
        "humanizer",
        &[
            ("SKILL.md", SKILL_MD.as_bytes()),
            ("references/套话.md", "- 综上所述\n".as_bytes()),
            ("notes.TXT", b"plain"),
            ("data.json", b"{\"a\": 1}"),
            ("scripts/check.py", b"print(1)"),
            ("cover.png", &[0x89, b'P', b'N', b'G']),
            ("latin1.md", &[0xE9, 0x74, 0xE9]),
            ("huge.md", "a".repeat(512 * 1024 + 1).as_bytes()),
            (".DS_Store", b"junk"),
            ("._SKILL.md", b"junk"),
            (".git/HEAD", b"ref: x"),
        ],
    )
}

#[test]
fn a_folder_brings_in_skill_md_and_its_text_files_and_lists_the_rest() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let out = import(&e, &the_skill(dir.path()));
    let id = imported_id(&out);
    let skill = &out["skill"];
    assert_eq!(skill["name"], "去 AI 味");
    assert_eq!(skill["description"], "改稿时去掉套话、 排比和空洞的总结。");
    assert_eq!(
        skill["files"],
        json!(["data.json", "notes.TXT", "references/套话.md"])
    );
    assert_eq!(
        skill["left_out"],
        json!(["cover.png", "huge.md", "latin1.md", "scripts/check.py"])
    );
    assert!(skill.get("on").is_none(), "no book asked about");
    let got = e.out("skill.get", json!({"skill": id}));
    assert_eq!(got["value"]["body"], "# 去 AI 味\n\n少用排比。\n");
    assert_eq!(got["value"]["files"][2]["text"], "- 综上所述\n");
    assert!(got.get("removed_at").is_none());

    // Picking the SKILL.md itself imports its folder.
    let again = import_as(&e, &the_skill(dir.path()).join("SKILL.md"), "keep_both");
    assert_eq!(again["skill"]["name"], "去 AI 味 2");
    assert_eq!(again["skill"]["files"], skill["files"]);
}

#[test]
fn a_zip_may_wrap_the_skill_in_one_folder_and_lend_it_its_name() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let wrapped = zip_file(
        dir.path(),
        "download (3).zip",
        &[
            (
                "fight-scenes/SKILL.md",
                b"---\ndescription: \"Use when: writing fights\"\n---\nBody\n",
            ),
            ("fight-scenes/beats.md", b"beats"),
            ("fight-scenes/run.sh", b"#!/bin/sh"),
            ("__MACOSX/fight-scenes/._SKILL.md", b"junk"),
        ],
    );
    let out = import(&e, &wrapped);
    imported_id(&out);
    assert_eq!(
        out["skill"]["name"], "fight-scenes",
        "the wrapping folder's name"
    );
    assert_eq!(out["skill"]["description"], "Use when: writing fights");
    assert_eq!(out["skill"]["files"], json!(["beats.md"]));
    assert_eq!(out["skill"]["left_out"], json!(["run.sh"]));

    // At the root of the .zip, a Skill without a name takes the file's.
    let flat = zip_file(
        dir.path(),
        "pacing.zip",
        &[("SKILL.md", b"---\ndescription: |\n  Slow down.\n---\n")],
    );
    let out = import(&e, &flat);
    assert_eq!(out["skill"]["name"], "pacing");
    assert_eq!(out["skill"]["description"], "Slow down.");
}

#[test]
fn what_is_not_a_skill_is_refused_by_name_and_nothing_is_stored() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let refused = |path: PathBuf, reason: &str, source: &str| {
        let out = import(&e, &path);
        assert_eq!(
            out,
            json!({"outcome": "refused", "reason": reason, "source": source}),
            "{}",
            path.display()
        );
    };
    refused(
        folder(d, "my-notes", &[("a.md", b"# notes")]),
        "no_skill_md",
        "my-notes",
    );
    refused(
        zip_file(
            d,
            "two.zip",
            &[("a/SKILL.md", SKILL_MD.as_bytes()), ("b/x.md", b"x")],
        ),
        "no_skill_md",
        "two.zip",
    );
    refused(
        folder(d, "nameless", &[("SKILL.md", b"---\nname: x\n---\nbody")]),
        "no_description",
        "nameless",
    );
    refused(
        folder(d, "plain", &[("SKILL.md", b"# no frontmatter")]),
        "no_description",
        "plain",
    );
    refused(
        folder(d, "latin1", &[("SKILL.md", &[b'-', b'-', b'-', 0xE9])]),
        "not_utf8",
        "latin1",
    );
    let mut big = SKILL_MD.to_owned();
    big.push_str(&"字".repeat(90_000));
    refused(
        folder(d, "big", &[("SKILL.md", big.as_bytes())]),
        "too_large",
        "big",
    );
    let chunk = "a".repeat(500 * 1024);
    let many: Vec<(String, &[u8])> = (0..5)
        .map(|i| (format!("ref{i}.md"), chunk.as_bytes()))
        .collect();
    let mut files: Vec<(&str, &[u8])> = vec![("SKILL.md", SKILL_MD.as_bytes())];
    files.extend(many.iter().map(|(p, b)| (p.as_str(), *b)));
    refused(folder(d, "heavy", &files), "too_large", "heavy");
    std::fs::write(d.join("broken.zip"), b"not a zip at all").unwrap();
    refused(d.join("broken.zip"), "unreadable", "broken.zip");
    refused(d.join("missing"), "unreadable", "missing");
    // Links are not followed: a linked SKILL.md is not read, another linked
    // file is only listed.
    #[cfg(unix)]
    {
        let outside = folder(d, "outside", &[("SKILL.md", SKILL_MD.as_bytes())]);
        let linked = folder(d, "linked", &[]);
        std::os::unix::fs::symlink(outside.join("SKILL.md"), linked.join("SKILL.md")).unwrap();
        refused(linked, "unreadable", "linked");
        let listed = folder(d, "listed", &[("SKILL.md", SKILL_MD.as_bytes())]);
        std::os::unix::fs::symlink(outside.join("SKILL.md"), listed.join("ref.md")).unwrap();
        let out = import(&e, &listed);
        assert_eq!(out["skill"]["left_out"], json!(["ref.md"]));
        e.call("skill.remove", json!({"skill": out["skill"]["id"]}));
    }
    assert_eq!(e.out("skill.list", json!({})), json!([]));
}

#[test]
fn the_same_name_asks_then_replaces_in_place_or_keeps_both() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let book = e.book();
    let first = imported_id(&import(&e, &the_skill(dir.path())));
    e.call(
        "skill.set_on",
        json!({"book": book, "skill": first, "on": false}),
    );

    let newer = folder(
        dir.path(),
        "newer",
        &[(
            "SKILL.md",
            "---\nname: 去 AI 味\ndescription: 第二版\n---\n新正文\n".as_bytes(),
        )],
    );
    let asked = import(&e, &newer);
    assert_eq!(asked["outcome"], "same_name");
    assert_eq!(asked["existing"]["id"], first);
    assert_eq!(
        names(&e),
        [json!("去 AI 味")],
        "nothing stored while asking"
    );

    let replaced = e.out(
        "skill.import",
        json!({"path": newer, "book": book, "on_same_name": "replace"}),
    );
    assert_eq!(imported_id(&replaced), first, "replacing keeps the id");
    assert_eq!(
        replaced["skill"]["on"], false,
        "answered for the book asked"
    );
    assert_eq!(replaced["skill"]["description"], "第二版");
    assert_eq!(
        e.out("skill.list", json!({"book": book}))[0]["on"],
        false,
        "the book's switch survives a replace"
    );

    let second = import_as(&e, &newer, "keep_both");
    assert_eq!(second["skill"]["name"], "去 AI 味 2");
    let third = import_as(&e, &newer, "keep_both");
    assert_eq!(third["skill"]["name"], "去 AI 味 3");
    assert_eq!(
        names(&e),
        [json!("去 AI 味 3"), json!("去 AI 味 2"), json!("去 AI 味")],
        "the newest first"
    );
    // Asked to resolve a clash that is not there: an ordinary import.
    let other = folder(
        dir.path(),
        "other",
        &[("SKILL.md", b"---\nname: other\ndescription: d\n---\n")],
    );
    assert_eq!(import_as(&e, &other, "replace")["skill"]["name"], "other");
}

#[test]
fn editing_keeps_names_unique_and_undo_puts_it_back() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let a = imported_id(&import(&e, &the_skill(dir.path())));
    let b = imported_id(&import(
        &e,
        &folder(
            dir.path(),
            "b",
            &[("SKILL.md", b"---\nname: pacing\ndescription: d\n---\n")],
        ),
    ));
    let clash = e.out("skill.update", json!({"skill": b, "name": " 去 AI 味 "}));
    assert_eq!(clash["outcome"], "same_name");
    assert_eq!(clash["existing"]["id"], a);
    assert_eq!(
        e.out("skill.get", json!({"skill": b}))["value"]["name"],
        "pacing",
        "the name is not saved"
    );

    let saved = e.out(
        "skill.update",
        json!({"skill": a, "name": "去套话", "body": "新正文"}),
    );
    assert_eq!(saved["outcome"], "saved");
    assert_eq!(saved["skill"]["name"], "去套话");
    let got = e.out("skill.get", json!({"skill": a}))["value"].clone();
    assert_eq!(got["body"], "新正文");
    assert_eq!(got["files"].as_array().unwrap().len(), 3, "files kept");
    e.ws().undo(&Actor::User).unwrap().unwrap();
    let back = e.out("skill.get", json!({"skill": a}))["value"].clone();
    assert_eq!(back["name"], "去 AI 味");
    assert_eq!(back["body"], "# 去 AI 味\n\n少用排比。\n");

    assert!(
        e.try_call("skill.update", json!({"skill": a, "description": "  "}))
            .is_err(),
        "a Skill keeps a description"
    );
    // The family is the author's: an Agent turn cannot write it.
    let agent = Actor::agent("s", 1, "c");
    for (name, input) in [
        ("skill.update", json!({"skill": a, "name": "x"})),
        ("skill.remove", json!({"skill": a})),
        ("skill.import", json!({"path": dir.path()})),
    ] {
        let err = e.ws().call(&agent, name, input).unwrap_err();
        assert!(err.to_string().contains("author's own"), "{name}: {err}");
    }
}

#[test]
fn removing_hides_a_skill_and_restoring_brings_it_back_whole() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (e.book(), e.book());
    let id = imported_id(&import(&e, &the_skill(dir.path())));
    e.call(
        "skill.set_on",
        json!({"book": one, "skill": id, "on": false}),
    );
    e.call("skill.remove", json!({"skill": id}));
    assert_eq!(e.out("skill.list", json!({"book": two})), json!([]));
    assert!(
        e.out("skill.get", json!({"skill": id}))["removed_at"].is_i64(),
        "still readable for its undo"
    );
    assert!(
        e.try_call(
            "skill.set_on",
            json!({"book": two, "skill": id, "on": false})
        )
        .is_err()
    );
    // A removed Skill's name is free again.
    let taken = imported_id(&import(&e, &the_skill(dir.path())));

    let back = e.out("skill.restore", json!({"skill": id}));
    assert_eq!(back["id"], id);
    assert_eq!(back["name"], "去 AI 味 2", "its name was taken meanwhile");
    let listed = e.out("skill.list", json!({"book": one}));
    let restored = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap();
    assert_eq!(restored["on"], false, "its switch came back with it");
    assert_eq!(restored["files"].as_array().unwrap().len(), 3);
    assert!(listed.as_array().unwrap().iter().any(|s| s["id"] == taken));

    // ⌘Z of the restore removes it again.
    e.ws().undo(&Actor::User).unwrap().unwrap();
    assert!(
        !ids(&e.out("skill.list", json!({}))).contains(&id),
        "removed again"
    );
}

#[test]
fn each_book_keeps_its_own_switch_and_new_skills_are_on_everywhere() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (e.book(), e.book());
    let id = imported_id(&import(&e, &the_skill(dir.path())));
    let on = |book: &str| e.out("skill.list", json!({"book": book}))[0]["on"].clone();
    assert_eq!((on(&one), on(&two)), (json!(true), json!(true)));

    e.call(
        "skill.set_on",
        json!({"book": one, "skill": id, "on": false}),
    );
    assert_eq!((on(&one), on(&two)), (json!(false), json!(true)));
    // Asking for what is already so changes nothing.
    e.call(
        "skill.set_on",
        json!({"book": one, "skill": id, "on": false}),
    );
    e.ws().undo(&Actor::User).unwrap().unwrap();
    assert_eq!(on(&one), json!(true), "⌘Z turns it back on");

    // A template saved from a book does not carry what it turned off.
    e.call(
        "skill.set_on",
        json!({"book": one, "skill": id, "on": false}),
    );
    let tpl = e.out(
        "project_template.save",
        json!({"book": one, "name": "带开关的", "description": ""}),
    )["id"]
        .clone();
    let made = e.out(
        "project.create",
        json!({"name": "从模板", "template_id": tpl}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(on(&made), json!(true));
}

#[test]
fn an_exported_zip_imports_back_as_the_same_skill() {
    let e = env();
    let dir = tempfile::tempdir().unwrap();
    let id = imported_id(&import(&e, &the_skill(dir.path())));
    e.out(
        "skill.update",
        json!({"skill": id, "name": "a: b \"c\"", "description": "line one\nline: two"}),
    );
    let at = dir.path().join("out.zip");
    let out = e.out("skill.export", json!({"skill": id, "path": at}));
    assert_eq!(out["name"], "a: b \"c\"");
    assert_eq!(out["bytes"], std::fs::metadata(&at).unwrap().len());

    let mut zip = zip::ZipArchive::new(std::fs::File::open(&at).unwrap()).unwrap();
    let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "a- b -c-/SKILL.md",
            "a- b -c-/data.json",
            "a- b -c-/notes.TXT",
            "a- b -c-/references/套话.md",
        ],
        "files left out are not in it"
    );
    drop(zip.by_name("a- b -c-/SKILL.md").unwrap());

    let before = e.out("skill.get", json!({"skill": id}))["value"].clone();
    e.call("skill.remove", json!({"skill": id}));
    let again = imported_id(&import(&e, &at));
    let after = e.out("skill.get", json!({"skill": again}))["value"].clone();
    let mut want = before.clone();
    want.as_object_mut().unwrap().remove("left_out");
    assert_eq!(after, want);
}
