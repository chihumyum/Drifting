//! Dates as the shelf wrote them in the interface language (counts are
//! `dr_i18n::number`). Months and days are `toLocaleString` /
//! `toLocaleDateString` of the 0.1 client's `views/shelf/shelf-format.ts`,
//! written out for the nine interface languages.

use dr_i18n::Locale;

pub use dr_ui::charts::{day_number, day_of_number, weekday, ymd};

const LONG_MONTHS: [(Locale, [&str; 12]); 5] = [
    (
        Locale::En,
        [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ],
    ),
    (
        Locale::Es,
        [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ],
    ),
    (
        Locale::De,
        [
            "Januar",
            "Februar",
            "März",
            "April",
            "Mai",
            "Juni",
            "Juli",
            "August",
            "September",
            "Oktober",
            "November",
            "Dezember",
        ],
    ),
    (
        Locale::Fr,
        [
            "janvier",
            "février",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ],
    ),
    (
        Locale::PtBr,
        [
            "janeiro",
            "fevereiro",
            "março",
            "abril",
            "maio",
            "junho",
            "julho",
            "agosto",
            "setembro",
            "outubro",
            "novembro",
            "dezembro",
        ],
    ),
];

/// Monday first, as the date's own format writes them.
fn weekday_name(locale: Locale, w: usize) -> &'static str {
    let names: [&str; 7] = match locale {
        Locale::ZhCn => ["周一", "周二", "周三", "周四", "周五", "周六", "周日"],
        Locale::ZhTw => ["週一", "週二", "週三", "週四", "週五", "週六", "週日"],
        Locale::Ja => ["月", "火", "水", "木", "金", "土", "日"],
        Locale::Ko => ["월", "화", "수", "목", "금", "토", "일"],
        Locale::En => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        Locale::Es => ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"],
        Locale::De => ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."],
        Locale::Fr => ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."],
        Locale::PtBr => ["seg.", "ter.", "qua.", "qui.", "sex.", "sáb.", "dom."],
    };
    names[w.min(6)]
}

/// The heat map's month under a week's column: 11月, Nov.
pub fn month(day: &str, locale: Locale) -> String {
    dr_i18n::date::short_month(ymd(day).1, locale)
}

/// A day as the heat map's hover card heads it: 11月2日周一, Mon, November 2.
pub fn day(day: &str, locale: Locale) -> String {
    let (_, m, d) = ymd(day);
    let w = weekday_name(locale, weekday(day));
    let long = || {
        LONG_MONTHS
            .iter()
            .find(|(l, _)| *l == locale)
            .map_or_else(|| m.to_string(), |(_, names)| names[m - 1].to_owned())
    };
    match locale {
        Locale::ZhCn | Locale::ZhTw => format!("{m}月{d}日{w}"),
        Locale::Ja => format!("{m}月{d}日({w})"),
        Locale::Ko => format!("{m}월 {d}일 ({w})"),
        Locale::En => format!("{w}, {} {d}", long()),
        Locale::Es => format!("{w}, {d} de {}", long()),
        Locale::De => format!("{w}, {d}. {}", long()),
        Locale::Fr => format!("{w} {d} {}", long()),
        Locale::PtBr => format!("{w}, {d} de {}", long()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_the_old_shelf_wrote_them() {
        assert_eq!(weekday("2024-01-01"), 0);
        assert_eq!(weekday("2024-11-23"), 5);
        assert_eq!(day_of_number(day_number("2024-02-29") + 1), "2024-03-01");
        assert_eq!(day("2024-11-23", Locale::ZhCn), "11月23日周六");
        assert_eq!(day("2024-11-23", Locale::En), "Sat, November 23");
        assert_eq!(day("2024-11-23", Locale::De), "Sa., 23. November");
        assert_eq!(day("2024-11-23", Locale::PtBr), "sáb., 23 de novembro");
        assert_eq!(month("2024-11-01", Locale::ZhCn), "11月");
        assert_eq!(month("2024-11-01", Locale::Fr), "nov.");
    }
}
