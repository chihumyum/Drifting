//! Words an author sees that say the wrong thing: one name for one thing, and
//! no sentence that takes the device for a Mac.
//! (The build already sees that every language has every key.)

use dr_i18n::{I18n, Key, Locale, Platform, PluralKey, keys};

/// Every string of `locale` with its key.
fn every_string(locale: Locale, platform: Platform) -> Vec<(&'static str, String)> {
    let strings = I18n::new(locale, platform);
    let plain = Key::all().map(|key| (key.name(), strings.t(key).to_owned()));
    let plural = PluralKey::all().flat_map(|key| {
        [0, 1, 2, 5]
            .map(|n| (key.name(), strings.plural(key, n, &[])))
            .into_iter()
    });
    plain.chain(plural).collect()
}

/// 「历史快照」 is one thing with one name: the row that opens the page, the
/// page's head, the import's report. In the other languages the page's head
/// decides too.
#[test]
fn the_history_snapshots_have_one_name() {
    let other_names: [(Locale, &[&str]); 9] = [
        (Locale::ZhCn, &["快照历史"]),
        (Locale::ZhTw, &["快照歷史"]),
        (Locale::En, &["napshot history"]),
        (Locale::Ja, &["スナップショット履歴"]),
        (Locale::Ko, &["스냅샷 기록"]),
        (
            Locale::Es,
            &["istorial de instantáneas", "apturas históricas"],
        ),
        (Locale::De, &["Momentaufnahme", "Verlaufsschnappsch"]),
        (Locale::Fr, &["istorique des instantanés"]),
        (Locale::PtBr, &["istórico de instantâneos"]),
    ];
    for (locale, others) in other_names {
        let strings = I18n::new(locale, Platform::Mac);
        let name = strings.t(keys::entry_snapshot::TITLE);
        let head = strings.t(keys::snapshot_history::TITLE);
        assert!(
            head.starts_with(name),
            "{locale:?}: the page is headed {head:?}, its row says {name:?}"
        );
        assert_eq!(
            strings.t(keys::entry_snapshot::OPEN),
            format!("{name}…"),
            "{locale:?}"
        );
        for (key, text) in every_string(locale, Platform::Mac) {
            for other in others {
                assert!(!text.contains(other), "{locale:?} {key}: {text:?}");
            }
        }
    }
}

/// SET-026: half of the statistics page was English in four languages.
#[test]
fn the_statistics_are_in_the_language_of_the_page() {
    let english = every_string(Locale::En, Platform::Mac);
    // Words the two languages share.
    let shared = ["v5Stats.medianWords", "v5Stats.readingMinutes"];
    for locale in [Locale::Es, Locale::De, Locale::Fr, Locale::PtBr] {
        for ((key, text), (_, en)) in every_string(locale, Platform::Mac).iter().zip(&english) {
            if key.starts_with("v5Stats.") && !shared.contains(key) {
                assert_ne!(text, en, "{locale:?} {key}");
            }
        }
    }
}

/// The same build runs on a Mac, a Windows PC and a phone, so a sentence about
/// where the changes are says 「这台设备」. A PC is named by the one sentence
/// only Windows shows (its missing picture codecs).
#[test]
fn no_sentence_takes_the_device_for_a_mac() {
    for locale in Locale::ALL {
        for platform in [Platform::Mac, Platform::Windows] {
            for (key, text) in every_string(locale, platform) {
                let names_a_mac = text
                    .match_indices("Mac")
                    .any(|(at, _)| !text[at + 3..].starts_with(|c: char| c.is_ascii_lowercase()));
                assert!(!names_a_mac, "{locale:?} {key}: {text:?}");
                if key != keys::memo_material::error::CODEC_UNAVAILABLE.name() {
                    assert!(!text.contains("PC"), "{locale:?} {key}: {text:?}");
                }
            }
        }
    }
}

/// XPL-009: the words of the public Alpha stayed in the welcome card and in
/// Settings › About when the client left it.
#[test]
fn no_sentence_calls_the_app_an_alpha() {
    for locale in Locale::ALL {
        for platform in [Platform::Mac, Platform::Windows] {
            for (key, text) in every_string(locale, platform) {
                assert!(
                    !text.to_lowercase().contains("alpha"),
                    "{locale:?} {key}: {text:?}"
                );
            }
        }
    }
}
