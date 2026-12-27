//! `VIEW-LANE-CARDS-APART`: the cards of a lane never overlap. Whatever puts
//! an entry on a scale, makes it longer or hangs it on one more lane also
//! moves the cards it runs into, in the same commit; one undo takes all of
//! it back.
mod common;
use common::*;
use dr_workspace::{Actor, RecordKey, WritePreconditions, WsError};
use serde_json::{Value, json};

struct Story {
    e: Env,
    b: String,
    lines: String,
    chapters: String,
    /// Two lanes of view `v`, which binds `lines`.
    a: String,
    c: String,
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_owned()
}

impl Story {
    fn new() -> Self {
        let e = env();
        let b = id(&e.out("project.create", json!({"name":"Lane cards"})));
        // The project's own view shows the same lanes: only `v` is looked at.
        let own = id(&e.out("timeline_view.list", json!({"book":b}))[0]);
        e.call("timeline_view.delete", json!({"book":b,"id":own}));
        let root = |template: &str| {
            let entries = e.out("entry.list", json!({"book":b}));
            let found = entries.as_array().unwrap().iter();
            id(found.clone().find(|x| x["template"] == template).unwrap())
        };
        let (lines, chapters) = (root("tpl-storylines"), root("tpl-manuscript"));
        let lane = |title: &str| {
            id(&e.out(
                "entry.create",
                json!({"book":b,"parent":lines,"template":"tpl-storyline","title":title}),
            ))
        };
        let (a, c) = (lane("Lane A"), lane("Lane C"));
        e.call(
            "timeline_view.put",
            json!({"book":b,"view":{"id":"v","name":"V","level":lines}}),
        );
        Self {
            e,
            b,
            lines,
            chapters,
            a,
            c,
        }
    }
    fn chapter(&self, title: &str) -> String {
        id(&self.e.out(
            "entry.create",
            json!({"book":self.b,"parent":self.chapters,"template":"tpl-chapter","title":title}),
        ))
    }
    fn place(&self, entry: &str, lane: Option<&str>, at: f64, span: Option<f64>) -> Value {
        self.e.call(
            "timeline_view.place",
            json!({"book":self.b,"view":"v","entry":entry,"lane":lane,"at":at,"span":span}),
        )
    }
    /// A chapter on `lane` at `at`.
    fn card(&self, title: &str, lane: &str, at: f64, span: Option<f64>) -> String {
        let entry = self.chapter(title);
        self.place(&entry, Some(lane), at, span);
        entry
    }
    fn hang(&self, entry: &str, lane: &str) {
        self.e.call(
            "membership.add",
            json!({"book":self.b,"host":lane,"member":entry}),
        );
    }
    fn raw(&self) -> Value {
        self.e
            .ws()
            .observe(&format!("book:{}", self.b))
            .unwrap()
            .value
    }
    fn at(&self, entry: &str) -> f64 {
        self.raw()["timeline_views"]["v"]["placements"][entry]["at"]
            .as_f64()
            .unwrap_or_else(|| panic!("{entry} is on the scale"))
    }
    fn all_at<const N: usize>(&self, entries: [&String; N]) -> [f64; N] {
        entries.map(|entry| self.at(entry))
    }
    /// One undo from here is back at `before`, one redo at `after`.
    fn undoes_to(&self, before: &Value, after: &Value) {
        assert_eq!(&self.raw(), after);
        let ws = self.e.ws();
        ws.undo(&Actor::User).unwrap().expect("undoable");
        assert_eq!(&self.raw(), before, "one undo takes all of it back");
        ws.redo(&Actor::User).unwrap().expect("redoable");
        assert_eq!(&self.raw(), after, "and one redo brings it again");
    }
    /// Stores each entry's `at` as an older build or a merge left it.
    fn store(&self, places: Vec<(String, f64)>) {
        self.e
            .ws()
            .library()
            .open_doc(&format!("book:{}", self.b), dr_store::OpenDoc::Existing)
            .unwrap()
            .write(dr_store::Origin::Import, move |d| {
                let placements = d
                    .get_map("timeline_views")
                    .ensure_mergeable_map("v")
                    .unwrap()
                    .ensure_mergeable_map("placements")
                    .unwrap();
                for (entry, at) in places {
                    placements
                        .ensure_mergeable_map(&entry)
                        .unwrap()
                        .insert("at", at)
                        .unwrap();
                }
            })
            .unwrap();
    }
}

#[test]
fn a_card_put_on_another_makes_it_and_the_ones_it_reaches_make_way() {
    let s = Story::new();
    let one = s.card("One", &s.a, 0.0, None);
    let two = s.card("Two", &s.a, 4.0, None);
    let far = s.card("Far", &s.a, 20.0, None);
    let elsewhere = s.card("Elsewhere", &s.c, 1.0, None);
    let new = s.chapter("New");
    let before = s.raw();

    // Before the middle of the first: it stays where it was put, the first
    // two go after it, and the push ends at the first room.
    s.place(&new, Some(&s.a), 1.0, None);
    assert_eq!(s.all_at([&new, &one, &two, &far]), [1.0, 5.0, 9.0, 20.0]);
    assert_eq!(s.at(&elsewhere), 1.0, "another lane is not in the way");
    let after = s.raw();
    s.undoes_to(&before, &after);

    // Past the middle of a card it goes right after it.
    s.place(&new, Some(&s.a), 7.5, None);
    assert_eq!(s.all_at([&one, &new, &two, &far]), [5.0, 9.0, 13.0, 20.0]);
    // Moved clear of everything, it moves nothing.
    s.place(&new, Some(&s.a), 40.0, None);
    assert_eq!(s.all_at([&one, &new, &two, &far]), [5.0, 40.0, 13.0, 20.0]);
}

#[test]
fn a_card_made_longer_pushes_the_ones_after_it() {
    let s = Story::new();
    let one = s.card("One", &s.a, 0.0, Some(2.0));
    let two = s.card("Two", &s.a, 3.0, Some(2.0));
    let three = s.card("Three", &s.a, 6.0, Some(2.0));
    let before = s.raw();
    // No lane named: it stays on the ones it is on.
    s.place(&one, None, 0.0, Some(5.0));
    assert_eq!(s.all_at([&one, &two, &three]), [0.0, 5.0, 7.0]);
    let after = s.raw();
    assert_eq!(
        after["timeline_views"]["v"]["placements"][&two]["span"], 2.0,
        "what makes way keeps its length"
    );
    s.undoes_to(&before, &after);
}

/// An entry hung on two lanes has one place on the scale: making way in one
/// it makes the other's cards make way too.
#[test]
fn a_card_on_two_lanes_carries_the_push_across() {
    let s = Story::new();
    let both = s.card("Both", &s.a, 5.0, None);
    s.hang(&both, &s.c);
    let below = s.card("Below", &s.c, 9.0, None);
    let new = s.chapter("New");
    let before = s.raw();
    s.place(&new, Some(&s.a), 3.0, None);
    assert_eq!(s.all_at([&new, &both, &below]), [3.0, 7.0, 11.0]);
    let after = s.raw();
    s.undoes_to(&before, &after);
}

#[test]
fn hanging_a_placed_entry_on_one_more_lane_finds_it_room_there() {
    let s = Story::new();
    let on_a = s.card("On A", &s.a, 10.0, None);
    let on_c = s.card("On C", &s.c, 9.0, None);
    let next_c = s.card("Next on C", &s.c, 13.0, None);
    let next_a = s.card("Next on A", &s.a, 15.0, None);
    let before = s.raw();
    // Inside `On C`, before its middle: it keeps its place.
    s.hang(&on_a, &s.c);
    assert_eq!(
        s.all_at([&on_a, &on_c, &next_c, &next_a]),
        [10.0, 14.0, 18.0, 15.0]
    );
    let after = s.raw();
    s.undoes_to(&before, &after);

    // Moved from one lane to the other by the author's own drag.
    let s = Story::new();
    let on_a = s.card("On A", &s.a, 10.0, None);
    let on_c = s.card("On C", &s.c, 9.0, None);
    let before = s.raw();
    s.e.call(
        "timeline_view.place",
        json!({"book":s.b,"view":"v","entry":on_a,"lane":s.c,"from_host":s.a,"at":12.0}),
    );
    assert_eq!(s.all_at([&on_c, &on_a]), [9.0, 13.0]);
    let after = s.raw();
    s.undoes_to(&before, &after);
}

#[test]
fn an_entry_or_a_lane_coming_back_finds_room() {
    let s = Story::new();
    let gone = s.card("Gone", &s.a, 4.0, None);
    let after_it = s.card("After it", &s.a, 8.0, None);
    s.e.call("entry.trash", json!({"book":s.b,"id":gone}));
    // Its place is free meanwhile.
    s.place(&after_it, None, 5.0, None);
    assert_eq!(s.at(&after_it), 5.0);
    let before = s.raw();
    s.e.call("entry.restore", json!({"book":s.b,"id":gone}));
    assert_eq!(s.all_at([&gone, &after_it]), [4.0, 8.0]);
    let after = s.raw();
    s.undoes_to(&before, &after);

    // A hidden lane is not in the way until it is shown again.
    let shared = s.card("Shared", &s.a, 20.0, None);
    s.hang(&shared, &s.c);
    let on_c = s.card("On C", &s.c, 30.0, None);
    s.e.call(
        "timeline_view.set_lane_hidden",
        json!({"book":s.b,"view":"v","lane":s.c,"hidden":true}),
    );
    s.store(vec![(on_c.clone(), 22.0)]);
    let before = s.raw();
    s.e.call(
        "timeline_view.set_lane_hidden",
        json!({"book":s.b,"view":"v","lane":s.c,"hidden":false}),
    );
    // `On C` lost its place with the lane and got one stored since.
    assert_eq!(s.all_at([&shared, &on_c]), [20.0, 24.0]);
    let after = s.raw();
    s.undoes_to(&before, &after);
}

/// Another level's lanes hold the view's cards in another way.
#[test]
fn binding_another_level_settles_the_cards_its_lanes_share() {
    let s = Story::new();
    let level = id(&s.e.out(
        "entry.create",
        json!({"book":s.b,"parent":null,"template":"tpl-storylines","title":"Second","level":true}),
    ));
    let lane = id(&s.e.out(
        "entry.create",
        json!({"book":s.b,"parent":level,"template":"tpl-storyline","title":"Together"}),
    ));
    let one = s.card("One", &s.a, 0.0, None);
    let two = s.card("Two", &s.c, 1.0, None);
    s.hang(&one, &lane);
    s.hang(&two, &lane);
    assert_eq!(s.all_at([&one, &two]), [0.0, 1.0], "two lanes, no overlap");
    let before = s.raw();
    s.e.call(
        "timeline_view.set_level",
        json!({"book":s.b,"view":"v","level":level}),
    );
    assert_eq!(s.all_at([&one, &two]), [0.0, 4.0]);
    let after = s.raw();
    s.undoes_to(&before, &after);
    s.e.call(
        "timeline_view.set_level",
        json!({"book":s.b,"view":"v","level":s.lines}),
    );
    assert_eq!(s.all_at([&one, &two]), [0.0, 4.0], "nothing moves back");
}

/// A whole view given at once lands apart, in the order it was given.
#[test]
fn a_view_put_with_cards_on_each_other_lands_apart() {
    let s = Story::new();
    let entries: Vec<String> = (0..4)
        .map(|i| s.card(&format!("Chapter {i}"), &s.a, 10.0 * f64::from(i), None))
        .collect();
    s.e.call(
        "timeline_view.put",
        json!({"book":s.b,"view":{"id":"v","name":"V","level":s.lines,
            "placements":entries.iter().enumerate()
                .map(|(i, entry)| json!({"entry":entry,"at":i,"span":2})).collect::<Vec<_>>()}}),
    );
    let at: Vec<f64> = entries.iter().map(|entry| s.at(entry)).collect();
    assert_eq!(at, [0.0, 2.0, 4.0, 6.0]);
}

/// Two devices can still merge into an overlap, and older builds stored
/// some. Nothing is written until an edit of that view, and then its cards
/// land from where the author saw them, not from the numbers stored.
#[test]
fn an_overlap_in_the_book_is_put_right_by_the_next_edit_of_its_view() {
    let s = Story::new();
    let one = s.card("One", &s.a, 0.0, None);
    let two = s.card("Two", &s.a, 10.0, None);
    let three = s.card("Three", &s.a, 30.0, None);
    s.store(vec![(two.clone(), 1.0)]);
    let stored = s.raw();
    // Neither a look nor an edit elsewhere writes the cards.
    s.e.out("timeline_view.list", json!({"book":s.b}));
    s.e.call(
        "entry.update",
        json!({"book":s.b,"id":one,"title":"One, renamed"}),
    );
    assert_eq!(s.all_at([&one, &two]), [0.0, 1.0]);
    s.e.ws().undo(&Actor::User).unwrap().expect("undoable");
    assert_eq!(s.raw(), stored);

    s.place(&three, None, 40.0, None);
    assert_eq!(s.all_at([&one, &two, &three]), [0.0, 4.0, 40.0]);
    let after = s.raw();
    s.undoes_to(&stored, &after);
}

/// What makes way is planned on the book as it is when the write lands: the
/// caller vouches for the card it puts down, not for the others.
#[test]
fn a_peer_moving_what_makes_way_meanwhile_is_no_conflict() {
    let s = Story::new();
    let one = s.card("One", &s.a, 0.0, None);
    let new = s.chapter("New");
    let shown =
        s.e.ws()
            .observe_records(
                &format!("book:{}", s.b),
                &[RecordKey::timeline_view("v").at(["placements", new.as_str()])],
            )
            .unwrap();
    let stale_one =
        s.e.ws()
            .observe_records(
                &format!("book:{}", s.b),
                &[RecordKey::timeline_view("v").at(["placements", one.as_str()])],
            )
            .unwrap();
    s.e.ws()
        .call(
            &Actor::agent("peer", 1, "move"),
            "timeline_view.place",
            json!({"book":s.b,"view":"v","entry":one,"at":2.0}),
        )
        .unwrap();
    let guard = |seen: Vec<dr_workspace::RecordObservation>| {
        WritePreconditions::default().with_shown(seen.into_iter().map(Into::into))
    };
    s.e.ws()
        .call_guarded(
            &Actor::User,
            "timeline_view.place",
            json!({"book":s.b,"view":"v","entry":new,"lane":s.a,"at":0.0}),
            guard(shown),
        )
        .unwrap();
    assert_eq!(s.all_at([&new, &one]), [0.0, 4.0]);
    // The card that was put down is held to what the caller saw of it.
    let after = s.raw();
    assert!(matches!(
        s.e.ws().call_guarded(
            &Actor::User,
            "timeline_view.place",
            json!({"book":s.b,"view":"v","entry":one,"at":50.0}),
            guard(stale_one),
        ),
        Err(WsError::Conflict(_))
    ));
    assert_eq!(s.raw(), after);
}
