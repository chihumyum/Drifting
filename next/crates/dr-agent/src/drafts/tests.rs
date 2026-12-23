use super::*;

/// A settled call and its result, as the runtime projects them.
fn settled(
    seq: u32,
    name: &str,
    arguments: Value,
    status: &str,
    output: Value,
) -> [ConversationEntry; 2] {
    // Local models number their calls anew in every message.
    let call = "call_0";
    let entry = |seq, kind: &str, payload| ConversationEntry {
        id: format!("s:{seq}"),
        session: "s".into(),
        turn: seq,
        kind: ConversationEntryKind::parse(kind),
        payload,
    };
    [
        entry(
            seq,
            "assistant",
            json!({"blocks":[{"kind":"tool_call","call":{"id":call,"name":name,"arguments":arguments}}],"usage":{},"complete":true}),
        ),
        entry(
            seq + 1,
            "tool_result",
            json!({"call":call,"status":status,"output":output}),
        ),
    ]
}

fn wrote(id: &str, title: &str, revision: u32) -> Value {
    json!({"draft":{"id":id,"title":title,"revision":revision}})
}

#[test]
fn a_draft_is_what_the_settled_calls_made_of_it() {
    let entries: Vec<_> = [
        settled(
            1,
            WRITE_TOOL,
            json!({"title":"甲","text":"风起了。雨也来了。"}),
            "success",
            wrote("d1", "甲", 1),
        ),
        settled(
            3,
            WRITE_TOOL,
            json!({"title":"乙","text":"另一份"}),
            "success",
            wrote("d2", "乙", 1),
        ),
        settled(
            5,
            EDIT_TOOL,
            json!({"draft":"d1","old_text":"雨也来了","new_text":"雨还没来"}),
            "success",
            wrote("d1", "甲", 2),
        ),
        // Refused: nothing changed.
        settled(
            7,
            EDIT_TOOL,
            json!({"draft":"d1","old_text":"没有的","new_text":"x"}),
            "error",
            json!({"error":{}}),
        ),
        settled(
            9,
            WRITE_TOOL,
            json!({"draft":"d2","title":"乙二","text":"重写"}),
            "success",
            wrote("d2", "乙二", 2),
        ),
        // A read names no written draft.
        settled(
            11,
            READ_TOOL,
            json!({"draft":"d1"}),
            "success",
            json!({"id":"d1","title":"甲","revision":2,"text":"别的"}),
        ),
    ]
    .concat();
    let drafts = of(&entries);
    assert_eq!(drafts.len(), 2);
    assert_eq!(
        (drafts[0].text.as_str(), drafts[0].revision, drafts[0].turn),
        ("风起了。雨还没来。", 2, 6)
    );
    assert_eq!(
        (
            drafts[1].title.as_str(),
            drafts[1].text.as_str(),
            drafts[1].revision
        ),
        ("乙二", "重写", 2)
    );
    assert_eq!(
        of(&entries[..1]),
        [],
        "a call without a result wrote nothing"
    );
}

#[test]
fn an_edit_replaces_text_found_exactly_once() {
    let edit = |old: &str| Edit {
        draft: "d1".into(),
        old_text: old.into(),
        new_text: "丙".into(),
    };
    assert_eq!(replaced("甲乙甲", &edit("乙")).unwrap(), "甲丙甲");
    assert!(replaced("甲乙甲", &edit("甲")).is_err());
    assert!(replaced("甲乙甲", &edit("丁")).is_err());
    assert!(replaced("甲乙甲", &edit("")).is_err());
}
