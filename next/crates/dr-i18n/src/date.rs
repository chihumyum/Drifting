//! Localized short month labels shared across shelf art and stats heatmaps.

use crate::Locale;

const SHORT_MONTHS: [(Locale, [&str; 12]); 6] = [
    (
        Locale::En,
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ],
    ),
    (
        Locale::Es,
        [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
        ],
    ),
    (
        Locale::De,
        [
            "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
        ],
    ),
    (
        Locale::Fr,
        [
            "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
            "nov.", "déc.",
        ],
    ),
    (
        Locale::PtBr,
        [
            "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.",
            "dez.",
        ],
    ),
    (
        Locale::Ko,
        [
            "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
        ],
    ),
];

/// Localized short month label for `month` in `1..=12` (`"11月"`, `"Nov"`, `"11월"`, ...).
pub fn short_month(month: usize, locale: Locale) -> String {
    let idx = month.clamp(1, 12) - 1;
    let table = match locale {
        Locale::ZhCn | Locale::ZhTw | Locale::Ja => return format!("{}月", idx + 1),
        Locale::En => &SHORT_MONTHS[0].1,
        Locale::Es => &SHORT_MONTHS[1].1,
        Locale::De => &SHORT_MONTHS[2].1,
        Locale::Fr => &SHORT_MONTHS[3].1,
        Locale::PtBr => &SHORT_MONTHS[4].1,
        Locale::Ko => &SHORT_MONTHS[5].1,
    };
    table[idx].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_month_covers_all_nine_locales() {
        assert_eq!(short_month(1, Locale::En), "Jan");
        assert_eq!(short_month(11, Locale::ZhCn), "11月");
        assert_eq!(short_month(11, Locale::ZhTw), "11月");
        assert_eq!(short_month(11, Locale::Ja), "11月");
        assert_eq!(short_month(11, Locale::Ko), "11월");
        assert_eq!(short_month(3, Locale::De), "Mär");
        assert_eq!(short_month(8, Locale::Fr), "août");
        assert_eq!(short_month(9, Locale::Es), "sept");
        assert_eq!(short_month(12, Locale::PtBr), "dez.");
    }
}
