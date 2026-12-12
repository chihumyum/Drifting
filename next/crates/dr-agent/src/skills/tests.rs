use super::*;
use dr_doc::skill::SkillInfo;
use dr_model::Timestamp;
use dr_model::skill::{SkillFile, SkillValue};

fn skill(n: usize, description: &str) -> StoredSkill {
    StoredSkill {
        id: SkillId::parse(&format!("s{n}")).unwrap(),
        info: SkillInfo {
            created_at: Timestamp(n as i64),
            updated_at: Timestamp(n as i64),
            removed_at: None,
        },
        value: SkillValue {
            name: format!("skill {n}"),
            description: description.into(),
            body: format!("body {n}"),
            files: vec![SkillFile {
                path: "refs/a.md".into(),
                text: "attached".into(),
            }],
            left_out: vec!["scripts/run.py".into()],
        },
    }
}

fn value(out: ToolOutput) -> Value {
    match out {
        ToolOutput::Value(v) => v,
        other => panic!("not a value: {other:?}"),
    }
}

fn error_code(out: ToolOutput) -> String {
    match out {
        ToolOutput::Error(v) => v["error"]["code"].as_str().unwrap().to_owned(),
        other => panic!("not an error: {other:?}"),
    }
}

#[test]
fn no_skill_on_means_no_list() {
    assert!(contribution(&[]).is_none());
}

#[test]
fn the_list_is_one_line_each_cut_and_capped() {
    let long = "说".repeat(DESCRIPTION_CHARS + 5);
    let skills: Vec<_> = (0..MAX_LISTED + 3)
        .map(|n| match n {
            0 => skill(n, &long),
            1 => skill(n, "first line\n  second line\n"),
            _ => skill(n, "short"),
        })
        .collect();
    let list = contribution(&skills).unwrap();
    assert_eq!(list.source, CONTEXT_SOURCE);
    let lines: Vec<_> = list.text.lines().collect();
    assert_eq!(lines.len(), MAX_LISTED + 2);
    assert_eq!(
        lines[0],
        format!("- skill 0: {}…", "说".repeat(DESCRIPTION_CHARS))
    );
    assert_eq!(lines[1], "- skill 1: first line second line");
    assert_eq!(
        lines[MAX_LISTED - 1],
        format!("- skill {}: short", MAX_LISTED - 1)
    );
    assert_eq!(
        lines[MAX_LISTED],
        format!(
            "({} skills are on; {MAX_LISTED} are listed. read_skill without a name lists them all.)",
            MAX_LISTED + 3
        )
    );
    // Last, what only Skills need saying: it never rides on a book with none.
    assert_eq!(format!("{}\n", lines[MAX_LISTED + 1]), SCRIPTS_NOTE);
    // Exactly the cap: no overflow line.
    let list = contribution(&skills[..MAX_LISTED]).unwrap();
    assert_eq!(list.text.lines().count(), MAX_LISTED + 1);
}

#[test]
fn read_skill_lists_opens_and_reads_a_file() {
    let skills = vec![skill(2, "two"), skill(1, "one")];
    let all = value(read(&skills, json!({})));
    assert_eq!(
        all,
        json!({"skills": [
            {"name": "skill 2", "description": "two"},
            {"name": "skill 1", "description": "one"},
        ]})
    );
    let one = value(read(&skills, json!({"name": " skill 1 "})));
    assert_eq!(
        one,
        json!({
            "name": "skill 1",
            "description": "one",
            "instructions": "body 1",
            "files": ["refs/a.md"],
            "not_imported": ["scripts/run.py"],
        })
    );
    assert_eq!(
        value(read(&skills, json!({"name": "SKILL 2"})))["name"],
        "skill 2"
    );
    let file = value(read(
        &skills,
        json!({"name": "skill 1", "file": "refs/a.md"}),
    ));
    assert_eq!(
        file,
        json!({"name": "skill 1", "file": "refs/a.md", "text": "attached"})
    );
    assert_eq!(
        error_code(read(
            &skills,
            json!({"name": "skill 1", "file": "scripts/run.py"})
        )),
        "not_imported"
    );
    assert_eq!(
        error_code(read(&skills, json!({"name": "skill 1", "file": "nope.md"}))),
        "not_found"
    );
    assert_eq!(
        error_code(read(&skills, json!({"name": "skill 9"}))),
        "not_found"
    );
    assert_eq!(
        error_code(read(&skills, json!({"file": "refs/a.md"}))),
        "invalid"
    );
    assert_eq!(error_code(read(&skills, json!({"path": "x"}))), "invalid");
}

#[test]
fn a_message_names_its_skills_in_its_payload() {
    let named = vec![NamedSkill {
        id: SkillId::parse("s1").unwrap(),
        name: "去 AI 味".into(),
    }];
    let payload = crate::images::user_payload("改这段", &[], &named);
    assert_eq!(
        payload,
        json!({"text": "改这段", "skills": [{"id": "s1", "name": "去 AI 味"}]})
    );
    assert_eq!(payload_skills(&payload), named);
    assert_eq!(
        crate::images::user_payload("改这段", &[], &[]),
        json!({"text": "改这段"})
    );
    assert!(payload_skills(&json!({"text": "x"})).is_empty());
}
