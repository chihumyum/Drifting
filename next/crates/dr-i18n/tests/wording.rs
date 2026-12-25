//! Words an author sees that say the wrong thing: one name for one thing.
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
        (Locale::De, &["Momentaufnahme"]),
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
