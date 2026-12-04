use dr_doc::prose::{EmbedKind, ProseDoc, ProseTxn};
use dr_model::id::{AssetId, EmbedId};
use dr_model::kind::EntityKind;
use dr_model::pos::PosKey;
use dr_model::prose::{EntityLink, Heading, InlineStyle};
use dr_model::{DocId, Origin};

use crate::autolink::is_word_char;
use crate::*;

fn prose(f: impl FnOnce(&mut ProseTxn<'_>) -> dr_doc::Result<()>) -> ProseDoc {
    let mut d = ProseDoc::create(DocId::parse("node:n1").unwrap(), 7).unwrap();
    let (r, _) = d.edit(Origin::User, f);
    r.unwrap();
    d
}

/// Paragraphs written one after another (each `\n` an Enter).
fn paragraphs(text: &str) -> ProseDoc {
    prose(|t| t.insert_paragraphs(0, text).map(|_| ()))
}

fn link(target: &str) -> EntityLink {
    EntityLink {
        target: target.into(),
        kind: EntityKind::Element,
        block: None,
        end_block: None,
        manual: false,
    }
}

#[test]
fn plain_text_is_one_line_per_paragraph() {
    let d = paragraphs("第一段\n\nthird\u{2028}line");
    assert_eq!(plain_text(&d.view()), "第一段\n\nthird\u{2028}line");
    let empty = paragraphs("");
    assert_eq!(plain_text(&empty.view()), "");
}

#[test]
fn embeds_read_as_their_text() {
    let tbl = EmbedId::parse("t1").unwrap();
    let mat = EmbedId::parse("m1").unwrap();
    let d = prose(|t| {
        t.insert_paragraphs(0, "前文\n后文")?;
        let w = t.insert_embed(3, &tbl, &EmbedKind::Table)?;
        w.add_col("c0", &PosKey::first())?;
        w.add_col("c1", &PosKey::first().after())?;
        w.add_row("r0", &PosKey::first())?;
        w.add_row("r1", &PosKey::first().after())?;
        w.set_cell("r0", "c0", "甲")?;
        w.set_cell("r0", "c1", "乙")?;
        w.set_cell("r1", "c1", "丁")?;
        t.insert_embed(0, &mat, &EmbedKind::Asset(AssetId::parse("as1").unwrap()))?;
        Ok(())
    });
    let v = d.view();
    let texts: Vec<String> = v.paragraphs().map(|p| block_text(&v, &p)).collect();
    assert_eq!(texts, vec!["", "前文", "甲\t乙\u{2028}\t丁", "后文"]);
    // The placeholder itself never reaches plain text.
    assert!(!plain_text(&v).contains('\u{FFFC}'));
}

#[test]
fn metrics_add_up_and_split_words_count_once() {
    let d = prose(|t| {
        t.insert_paragraphs(0, "hello world\n她叫安娜。")?;
        // hel**lo**: the 0.1 client counted this as two words.
        t.set_style(3..5, &InlineStyle::Bold)
    });
    let v = d.view();
    let mut total = TextMetrics::default();
    for p in v.paragraphs() {
        total += text_metrics(&block_text(&v, &p));
    }
    assert_eq!(
        total,
        TextMetrics {
            words: 6,
            chars: 16
        }
    );
    assert_eq!(count_words(&plain_text(&v)), total.words);
}

#[test]
fn outline_lists_the_three_levels_alike() {
    let d = prose(|t| {
        t.insert_paragraphs(0, "序\n  一  \n正文\n正文\n \n二\n三\n正文")?;
        t.set_heading(2, Some(Heading::H1))?; // "  一  "
        t.set_heading(14, Some(Heading::H2))?; // " " (empty after trim)
        t.set_heading(16, Some(Heading::H2))?; // 二
        t.set_heading(18, Some(Heading::H3)) // 三
    });
    let items = outline(&d.view());
    let got: Vec<(usize, Heading, &str, usize)> = items
        .iter()
        .map(|i| (i.ord, i.heading, i.text.as_str(), i.paragraphs_after))
        .collect();
    assert_eq!(
        got,
        vec![
            (1, Heading::H1, "一", 2),
            (5, Heading::H2, "二", 0),
            (6, Heading::H3, "三", 1),
        ]
    );
    assert!(items.iter().all(|i| i.block_id.is_some()));
}

fn names(list: &[(&str, &str)]) -> LinkMatcher<String> {
    LinkMatcher::new(list.iter().map(|(n, t)| LinkName::new(*n, t.to_string())))
}

fn found(m: &LinkMatcher<String>, text: &str) -> Vec<(usize, usize, String)> {
    m.find(text)
        .into_iter()
        .map(|x| (x.range.start, x.range.end, m.target(&x).clone()))
        .collect()
}

#[test]
fn matcher_is_leftmost_longest_verbatim_and_non_overlapping() {
    // The 0.1 client's own cases (entity_link_tests.rs), in scalar offsets.
    let m = names(&[("山", "short"), ("远山", "long"), ("A+B", "literal")]);
    assert_eq!(
        found(&m, "远山 A+B 山"),
        vec![
            (0, 2, "long".into()),
            (3, 6, "literal".into()),
            (7, 8, "short".into())
        ]
    );
    // Case-sensitive; and since 2026-12-04 not inside 「Miranda」 (0.1 found
    // it there too: word boundaries, the next test).
    let m = names(&[("Mira", "m")]);
    assert_eq!(found(&m, "🙂Miranda mira Mira"), vec![(14, 18, "m".into())]);
    // Overlapping candidates: the leftmost wins, then the longest there.
    let m = names(&[
        ("安娜·卡列尼娜", "anna"),
        ("卡列尼娜", "karenina"),
        ("娜·卡", "x"),
    ]);
    assert_eq!(
        found(&m, "安娜·卡列尼娜和卡列尼娜"),
        vec![(0, 7, "anna".into()), (8, 12, "karenina".into())]
    );
    assert_eq!(found(&m, "娜·卡列尼娜"), vec![(0, 3, "x".into())]);
}

#[test]
fn matcher_names_are_trimmed_and_later_targets_win() {
    let m = names(&[
        ("灯塔", "first"),
        ("  ", "blank"),
        ("", "empty"),
        (" 灯塔 ", "chapter"),
        ("北塔", "tower"),
    ]);
    assert_eq!(m.names().len(), 2);
    assert_eq!(
        found(&m, "灯塔北塔"),
        vec![(0, 2, "chapter".into()), (2, 4, "tower".into())]
    );
    let none: LinkMatcher<String> = LinkMatcher::new([]);
    assert!(none.find("anything").is_empty());
}

/// A Latin name stops at word boundaries; a Chinese end is not checked (the
/// author, 2026-12-04, r1204b A).
#[test]
fn latin_names_match_only_on_word_boundaries() {
    // The sample's 「Elizabeth Bennetbeth」: the alias 「Eliza」 inside
    // 「Elizabeth」 is no match; on its own, or before punctuation, it is.
    let m = names(&[("Elizabeth Bennet", "e"), ("Eliza", "e"), ("Bennet", "b")]);
    assert_eq!(found(&m, "with Elizabeth at"), vec![]);
    assert_eq!(
        found(&m, "Eliza, Eliza's, “Eliza.” Elizabeth Bennet"),
        vec![
            (0, 5, "e".into()),
            (7, 12, "e".into()),
            (17, 22, "e".into()),
            (25, 41, "e".into())
        ]
    );
    // The name that fails at a place does not hide one starting inside it.
    assert_eq!(found(&m, "Elizabeth Bennet's"), vec![(0, 16, "e".into())]);
    assert_eq!(found(&m, "Elizabeth Bennets"), vec![]);
    assert_eq!(found(&m, "Elizabeth Bennett"), vec![]);
    let m2 = names(&[("Eliza", "e"), ("Bennet", "b")]);
    assert_eq!(found(&m2, "Elizabeth Bennet"), vec![(10, 16, "b".into())]);
    // Nor a shorter name at the same place.
    let m = names(&[("Mr. B", "long"), ("Mr", "short")]);
    assert_eq!(found(&m, "Mr. Bx"), vec![(0, 2, "short".into())]);
    // The text's letter before the name counts too.
    let m = names(&[("Ann", "a")]);
    assert_eq!(found(&m, "JoAnn, Anne, Ann"), vec![(13, 16, "a".into())]);
    // Digits are part of a word on both sides.
    let m = names(&[("R2", "r"), ("7", "seven")]);
    assert_eq!(
        found(&m, "R2D2 R2 2R2 7 77 a7 7号"),
        vec![
            (5, 7, "r".into()),
            (12, 13, "seven".into()),
            (20, 21, "seven".into())
        ]
    );
    // Accented letters are letters: in the text and in the name.
    let m = names(&[("Rene", "r"), ("José", "j"), ("Zoë", "z")]);
    assert_eq!(found(&m, "Reneé René Rene"), vec![(11, 15, "r".into())]);
    assert_eq!(found(&m, "Josén José"), vec![(6, 10, "j".into())]);
    assert_eq!(found(&m, "Zoëy Zoë"), vec![(5, 8, "z".into())]);
    assert_eq!(found(&m, "éRene ñRene"), vec![]);
    // A combining accent belongs to the letter before it.
    assert_eq!(found(&m, "Rene\u{301} Rene"), vec![(6, 10, "r".into())]);
    // Full-width Latin letters and digits are letters and digits.
    let m = names(&[("ＡＢ", "ab")]);
    assert_eq!(found(&m, "ＡＢＣ ＡＢ"), vec![(4, 6, "ab".into())]);
    // A Chinese end is not checked: 「阿Q」 before 「正传」, a Chinese name
    // inside a longer Chinese word, 「Q」 right after a Chinese character.
    let m = names(&[("阿Q", "q"), ("安娜", "anna"), ("Q", "qq")]);
    assert_eq!(
        found(&m, "阿Q正传，安娜贝尔说阿Q"),
        vec![
            (0, 2, "q".into()),
            (5, 7, "anna".into()),
            (10, 12, "q".into())
        ]
    );
    assert_eq!(found(&m, "阿Qx 小Q QQ"), vec![(5, 6, "qq".into())]);
    // Other scripts are not Latin: a Cyrillic or Greek letter next to a
    // Latin name does not stop it, as a Chinese one does not.
    let m = names(&[("Anna", "a")]);
    assert_eq!(
        found(&m, "Annaя Anna"),
        vec![(0, 4, "a".into()), (6, 10, "a".into())]
    );
    // A name whose end is not a letter or digit is not checked there.
    let m = names(&[("Mr.", "mr"), ("“Darcy”", "q")]);
    assert_eq!(
        found(&m, "Mr.Darcy x“Darcy”y"),
        vec![(0, 3, "mr".into()), (10, 17, "q".into())]
    );
}

#[test]
fn word_chars_are_latin_letters_and_digits() {
    for c in [
        'a', 'Z', '0', '9', 'é', 'ñ', 'ß', 'ø', 'Ł', 'ơ', 'ạ', 'ﬁ', 'Ａ', 'ｚ', '０', '\u{301}',
    ] {
        assert!(is_word_char(c), "{c:?}");
    }
    for c in [
        ' ', '.', '\'', '’', '-', '_', '×', '÷', '阿', 'の', '한', 'я', 'λ', '¹', '①', '🙂',
    ] {
        assert!(!is_word_char(c), "{c:?}");
    }
}

#[test]
fn suggestions_skip_what_is_linked_already() {
    let d = prose(|t| {
        t.insert_paragraphs(0, "林凯在北塔等信\n北塔的灯，林凯")?;
        t.link_entity(0..2, &link("hero"))?; // 林凯 linked
        t.link_entity(3..4, &link("tower"))?; // only 北 of 北塔
        t.set_style(9..10, &InlineStyle::Bold) // 塔 of the second 北塔, bold
    });
    let m = LinkMatcher::new([
        LinkName::new("林凯", LinkTarget::new(EntityKind::Element, "hero")),
        LinkName::new("北塔", LinkTarget::new(EntityKind::Element, "tower")),
    ]);
    let got: Vec<(std::ops::Range<usize>, String)> = m
        .suggest(&d.view())
        .into_iter()
        .map(|s| (s.range, s.target.id))
        .collect();
    assert_eq!(
        got,
        vec![
            (3..5, "tower".into()),
            (8..10, "tower".into()),
            (13..15, "hero".into())
        ]
    );
    // A link to another target on the same text does not stop a suggestion.
    let other = LinkMatcher::new([LinkName::new(
        "林凯",
        LinkTarget::new(EntityKind::Node, "chapter-2"),
    )]);
    assert_eq!(other.suggest(&d.view()).len(), 2);
}

mod properties {
    use proptest::prelude::*;

    use crate::*;

    /// The 0.1 matcher (`detect` in `entity_links.rs`), over scalars, with
    /// the word boundaries of 2026-12-04: at each position try the names
    /// longest first, skipping one whose Latin end runs on into a Latin
    /// letter or digit of the text (here: a–c, é, 1); on a match jump past
    /// it.
    fn reference(text: &[char], names: &[Vec<char>]) -> Vec<(usize, usize, usize)> {
        let latin = |c: Option<&char>| c.is_some_and(|c| matches!(c, 'a'..='c' | 'é' | '1'));
        let mut order: Vec<usize> = (0..names.len()).collect();
        order.sort_by(|a, b| names[*b].len().cmp(&names[*a].len()));
        let mut out = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let fits = |i: usize| {
                let name = &names[i];
                let end = at + name.len();
                text[at..].starts_with(name)
                    && !(latin(name.first()) && at > 0 && latin(text.get(at - 1)))
                    && !(latin(name.last()) && latin(text.get(end)))
            };
            match order.iter().find(|&&i| fits(i)) {
                Some(&i) => {
                    out.push((at, at + names[i].len(), i));
                    at += names[i].len();
                }
                None => at += 1,
            }
        }
        out
    }

    proptest! {
        #[test]
        fn matcher_agrees_with_the_old_scan(
            names in proptest::collection::btree_set("[安娜卡列a-cé1🙂]{1,4}", 1..8),
            text in "[安娜卡列a-cé1🙂 ]{0,40}",
        ) {
            let names: Vec<String> = names.into_iter().collect();
            let m = LinkMatcher::new(names.iter().enumerate().map(|(i, n)| LinkName::new(n.clone(), i)));
            let got: Vec<(usize, usize, usize)> = m
                .find(&text)
                .iter()
                .map(|x| (x.range.start, x.range.end, *m.target(x)))
                .collect();
            let chars: Vec<char> = text.chars().collect();
            let pats: Vec<Vec<char>> = names.iter().map(|n| n.chars().collect()).collect();
            prop_assert_eq!(got, reference(&chars, &pats));
        }
    }
}

#[test]
fn live_counts_follow_the_editor_paragraph_by_paragraph() {
    let d = prose(|t| {
        t.insert_paragraphs(0, "安娜走了\nHello world\n")?;
        let at = t.view().paragraph_start(t.view().len() - 1);
        let w = t.insert_embed(at, &EmbedId::parse("t1").unwrap(), &EmbedKind::Table)?;
        w.add_col("c0", &PosKey::first())?;
        w.add_row("r0", &PosKey::first())?;
        w.set_cell("r0", "c0", "格子里")
    });
    let mut live = LiveCount::from_view(&d.view());
    // As the index counts it: the table by its cells.
    let mut want = TextMetrics::default();
    for p in d.view().paragraphs() {
        want += text_metrics(&block_text(&d.view(), &p));
    }
    assert_eq!(live.total(), want);
    assert_eq!(live.total().words, 4 + 2 + 3);

    // The editor's lines: typing in the first, Enter in the second.
    let mut lines = vec![
        "安娜走了。".to_string(),
        "Hello".to_string(),
        " world".to_string(),
        "\u{FFFC}".to_string(),
    ];
    live.splice(0, 1, 1);
    live.splice(1, 1, 2);
    assert!(!live.is_current());
    // The table's line is not asked for: its count did not change.
    let mut asked = Vec::new();
    live.recount(|i| {
        asked.push(i);
        lines[i].clone()
    });
    assert_eq!(asked, vec![0, 1, 2]);
    assert_eq!(live.total().words, 4 + 2 + 3);
    assert_eq!(live.total().chars, 5 + 5 + 6 + 3);
    // Deleting a paragraph needs no recount.
    lines.remove(2);
    live.splice(2, 1, 0);
    assert!(live.is_current());
    assert_eq!(live.total().words, 4 + 1 + 3);
    // A placeholder in a line is no character (paragraph_text drops it).
    assert_eq!(paragraph_metrics("ab\u{FFFC}cd").chars, 4);
    assert_eq!(paragraph_metrics("ab\u{FFFC}cd").words, 1);

    // The book from the index, with the open chapter's live count.
    let book = TextMetrics {
        words: 1000,
        chars: 2000,
    };
    let indexed = TextMetrics {
        words: 9,
        chars: 22,
    };
    assert_eq!(
        with_live(book, indexed, live.total()),
        TextMetrics {
            words: 1000 - 9 + 8,
            chars: 2000 - 22 + live.total().chars
        }
    );
}

mod live_splices {
    use proptest::prelude::*;

    use crate::{LiveCount, TextMetrics, paragraph_metrics};

    const POOL: &[&str] = &["安娜", "Hello", " ", "，", "a b c", "\u{FFFC}", ""];

    proptest! {
        /// Any splices, then a recount from the lines: the same total as
        /// counting the lines afresh.
        #[test]
        fn splices_and_a_recount_give_a_fresh_count(
            start in proptest::collection::vec(0..POOL.len(), 0..20),
            edits in proptest::collection::vec((0usize..30, 0usize..4, proptest::collection::vec(0..POOL.len(), 0..4)), 1..10),
        ) {
            let mut lines: Vec<String> = start.iter().map(|i| POOL[*i].to_string()).collect();
            let mut live = LiveCount::new(&lines);
            for (at, removed, inserted) in &edits {
                let at = (*at).min(lines.len());
                let end = (at + removed).min(lines.len());
                lines.splice(at..end, inserted.iter().map(|i| POOL[*i].to_string()));
                live.splice(at, *removed, inserted.len());
            }
            live.recount(|i| lines[i].clone());
            let mut want = TextMetrics::default();
            for l in &lines {
                want += paragraph_metrics(l);
            }
            prop_assert_eq!(live.total(), want);
            prop_assert_eq!(live.len(), lines.len());
        }
    }
}

#[test]
fn entry_body_plain_text_metrics_live_count_and_outline_cover_every_format() {
    use dr_doc::prose::Run;
    use dr_model::kind::ListKind;
    use dr_model::prose::{BlockAttrs, InlineMarks, LINE_BREAK};

    let mut d = ProseDoc::create(DocId::parse("body:e1/m1").unwrap(), 17).unwrap();
    let tbl = EmbedId::parse("tbl-all").unwrap();
    let (r, _) = d.edit(Origin::User, |t| {
        let lines = [
            "第一章",
            "无序列表项",
            "有序列表项",
            "任务核查项",
            "let orbit = 42;",
            "提示块提醒",
            "正文含高亮词与inline_fn调用",
        ];
        t.insert_paragraphs(0, &lines.join("\n"))?;

        let starts: Vec<usize> = t.view().paragraphs().map(|p| p.range.start).collect();
        t.set_heading(starts[0], Some(Heading::H1))?;
        t.set_block_attrs(
            starts[1],
            &BlockAttrs {
                list: Some(ListKind::Bullet),
                list_level: 0,
                ..BlockAttrs::default()
            },
        )?;
        t.set_block_attrs(
            starts[2],
            &BlockAttrs {
                list: Some(ListKind::Ordered),
                list_level: 1,
                ..BlockAttrs::default()
            },
        )?;
        t.set_block_attrs(
            starts[3],
            &BlockAttrs {
                list: Some(ListKind::Task),
                checked: true,
                ..BlockAttrs::default()
            },
        )?;
        t.set_block_attrs(
            starts[4],
            &BlockAttrs {
                code_block: Some("rust".into()),
                ..BlockAttrs::default()
            },
        )?;
        t.set_block_attrs(
            starts[5],
            &BlockAttrs {
                callout: Some("info".into()),
                ..BlockAttrs::default()
            },
        )?;

        // "正文含高亮词与inline_fn调用" -> highlight on "高亮词" (offset +3..+6), code on "inline_fn" (+7..+16)
        let rich_start = starts[6];
        t.set_style(
            rich_start + 3..rich_start + 6,
            &InlineStyle::Highlight("yellow".into()),
        )?;
        t.set_style(rich_start + 7..rich_start + 16, &InlineStyle::Code)?;

        // Insert a 2x2 table at the end with rich marks and a soft line break.
        let end_para = t.split(t.view().len() - 1)?;
        let w = t.insert_embed(end_para, &tbl, &EmbedKind::Table)?;
        w.add_col("c0", &PosKey::first())?;
        w.add_col("c1", &PosKey::first().after())?;
        w.add_row("r0", &PosKey::first())?;
        w.add_row("r1", &PosKey::first().after())?;
        drop(w);
        t.set_table_cell_runs_v3(
            &tbl,
            "r0",
            "c0",
            &[Run {
                text: "表头甲".into(),
                marks: InlineMarks {
                    bold: true,
                    ..InlineMarks::default()
                },
            }],
            &[],
        )?;
        t.set_table_cell_runs_v3(
            &tbl,
            "r0",
            "c1",
            &[Run {
                text: "cell_code".into(),
                marks: InlineMarks {
                    code: true,
                    highlight: Some("amber".into()),
                    ..InlineMarks::default()
                },
            }],
            &[],
        )?;
        t.set_table_cell_runs_v3(
            &tbl,
            "r1",
            "c0",
            &[
                Run {
                    text: "首行".into(),
                    marks: InlineMarks::default(),
                },
                Run {
                    text: LINE_BREAK.to_string(),
                    marks: InlineMarks::default(),
                },
                Run {
                    text: "次行".into(),
                    marks: InlineMarks::default(),
                },
            ],
            &[],
        )?;
        t.table(&tbl)?.set_cell("r1", "c1", "终格")
    });
    r.unwrap();

    let v = d.view();
    let plain = plain_text(&v);
    assert!(!plain.contains('\u{FFFC}'));
    for needle in [
        "第一章",
        "无序列表项",
        "有序列表项",
        "任务核查项",
        "let orbit = 42;",
        "提示块提醒",
        "正文含高亮词与inline_fn调用",
        "表头甲\tcell_code\u{2028}首行\u{2028}次行\t终格",
    ] {
        assert!(plain.contains(needle), "missing {needle:?} in {plain:?}");
    }

    let mut by_block = TextMetrics::default();
    for p in v.paragraphs() {
        by_block += text_metrics(&block_text(&v, &p));
    }
    let live = LiveCount::from_view(&v);
    assert_eq!(live.total(), by_block);
    assert_eq!(count_words(&plain), by_block.words);

    let items = outline(&v);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].heading, Heading::H1);
    assert_eq!(items[0].text, "第一章");
    // 6 formatted body blocks + 1 table block + 1 trailing empty block after split/embed = check exact count:
    assert_eq!(items[0].paragraphs_after, v.paragraphs().count() - 1);
}
