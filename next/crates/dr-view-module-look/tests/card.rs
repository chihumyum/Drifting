//! r1205 B2 (the author, 2026-12-05, 「都按推荐」 to the left-column
//! prototype's question 5): a module of the author's own on a board card is
//! its own 一块 box tree with only what is filled, gaps and padding halved,
//! fixed widths at three quarters, the outermost edge, ground and corner
//! left to the card, and type a size smaller.

use std::collections::BTreeMap;

use dr_model::custom_module::values::BlockValue;
use dr_model::custom_module::{
    Background, Border, Column, ColumnFill, Decoration, LookSize, ModuleValue, TextSize,
};
use dr_ui::{Appearance, Theme};
use dr_view_module_look::card::{WIDTH_SHARE, card_plan, card_theme};
use dr_view_module_look::paint::type_px;
use dr_view_module_look::plan::plan;
use dr_view_module_look::{NoNames, PBox, PEach, PNode, Plan, Scope, Words};

struct Zh;

impl Words for Zh {
    fn count_of(&self, count: usize, list: &str) -> String {
        format!("{count} 个{list}")
    }
}

fn sample(name: &str) -> ModuleValue {
    dr_testkit::samples::modules()
        .into_iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("no sample module {name}"))
}

fn block(module: &ModuleValue, values: &Scope) -> Plan {
    plan(module, values, LookSize::Block, &Zh)
}

fn root(plan: &Plan) -> &PBox {
    match &plan.root {
        PNode::Box(b) => b,
        other => panic!("the root is a box, not {other:?}"),
    }
}

fn texts(plan: &Plan) -> Vec<String> {
    let mut out = Vec::new();
    plan.root.walk(&mut |n| {
        if let PNode::Text(t) = n {
            out.push(t.text.clone());
        }
    });
    out
}

fn first_each(n: &PNode) -> Option<&PEach> {
    match n {
        PNode::Each(e) => Some(e),
        PNode::Box(b) => b.kids.iter().find_map(first_each),
        _ => None,
    }
}

#[test]
fn a_module_with_nothing_filled_is_not_on_the_card() {
    for module in dr_testkit::samples::modules() {
        assert_eq!(
            card_plan(&block(&module, &Scope::empty())),
            None,
            "{}",
            module.name
        );
        assert_eq!(
            card_plan(&block(&module, &Scope::blank(&module))),
            None,
            "{}",
            module.name
        );
        assert!(
            card_plan(&block(&module, &Scope::sample(&module))).is_some(),
            "{}",
            module.name
        );
    }
}

#[test]
fn words_beside_an_empty_value_go_with_it() {
    let arc = sample("人物弧光");
    let values = BTreeMap::from([(
        "want".to_owned(),
        BlockValue::Text("找回那块怀表".to_owned()),
    )]);
    let laid = block(&arc, &Scope::read(&values, &NoNames));
    // The page draws both rows, the empty one with a dash.
    assert!(texts(&laid).contains(&"需要".to_owned()));
    let card = card_plan(&laid).expect("a filled value");
    let blocks: Vec<&str> = card
        .root
        .values()
        .iter()
        .map(|v| v.block.as_str())
        .collect();
    assert_eq!(blocks, ["want"], "only what is filled");
    assert_eq!(
        texts(&card),
        ["想要"],
        "the words beside it, not the empty row's"
    );
    // A list with no item that has anything is left out.
    assert!(first_each(&card.root).is_none());
}

#[test]
fn a_card_halves_the_spacing_and_leaves_the_outermost_surface_to_the_card() {
    let rule = sample("魔法规则卡");
    let page = block(&rule, &Scope::sample(&rule));
    let card = card_plan(&page).unwrap();
    let (was, now) = (root(&page), root(&card));
    assert_eq!(
        (was.border, was.bg, was.radius, was.pad),
        (Border::Sand, Background::Paper, 4.0, 16.0)
    );
    assert_eq!(
        (now.border, now.bg, now.radius, now.pad),
        (Border::None, Background::None, 0.0, 0.0),
        "the card is the paper"
    );
    assert_eq!(
        now.deco,
        Decoration::Arc,
        "only the edge, ground and corner go"
    );
    assert_eq!(now.gap, was.gap / 2.0);
    assert_eq!(
        now.cols,
        [
            Column::Fill(ColumnFill::Fill),
            Column::Fixed((96.0 * WIDTH_SHARE) as u16)
        ]
    );

    // Further in: a list's gap halved, a grid's fixed columns at three
    // quarters, an inner box's edge kept.
    let chronology = sample("世界观年表");
    let page = block(&chronology, &Scope::sample(&chronology));
    let card = card_plan(&page).unwrap();
    let (was, now) = (
        first_each(&page.root).unwrap(),
        first_each(&card.root).unwrap(),
    );
    assert_eq!(now.gap, was.gap / 2.0);
    // 世界观年表's eras hold a list of events, each event a grid row.
    let events = now.items[0]
        .body
        .kids
        .iter()
        .find_map(first_each)
        .expect("the events of the first era");
    assert_eq!(events.gap, 2.0, "a list's gap halved too");
    assert_eq!(
        events.items[0].body.cols,
        [
            Column::Fixed(48),
            Column::Fill(ColumnFill::Fill),
            Column::Fixed(90)
        ],
        "64 / fill / 120 at three quarters"
    );
    let arc = sample("人物弧光");
    let card = card_plan(&block(&arc, &Scope::sample(&arc))).unwrap();
    let item = &first_each(&card.root).unwrap().items[0].body;
    assert_eq!((item.border, item.pad), (Border::Hair, 4.0));
}

#[test]
fn a_cards_type_is_a_size_smaller() {
    let page = Theme::fixed(Appearance::Light);
    let card = card_theme(page);
    let s = page.scale;
    // The prototype's 13/18, 12/17, 11/15 and 10.5/16 on the smallest
    // interface size, where the page has 16, 14, 13 and 12.
    assert_eq!(type_px(TextSize::Title, &card).0, s.heading - 3.0);
    assert_eq!(
        type_px(TextSize::Body, &card),
        (s.body - 2.0, s.line_body - 3.0)
    );
    assert_eq!(type_px(TextSize::Small, &card).0, s.secondary - 2.0);
    assert_eq!(
        type_px(TextSize::Note, &card),
        (s.caption - 1.5, s.line_caption)
    );
}
