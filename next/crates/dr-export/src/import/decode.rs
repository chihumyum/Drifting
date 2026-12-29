//! The words of a text file, whatever it was saved in.
//!
//! UTF-8, and UTF-16 with its mark, say so themselves. Old Chinese
//! manuscripts say nothing: GBK (GB 18030) from the mainland, Big5 from
//! Taiwan and Hong Kong, now and then UTF-16 without its mark. Those are
//! tried when the bytes are not UTF-8, and one is taken only when it reads
//! the whole file and the result looks like Chinese ([`likeness`]): the
//! same bytes are often valid in several, as rare characters nobody writes.

use encoding_rs::{BIG5, Encoding, GB18030, UTF_16BE, UTF_16LE};

use super::ImportWarning;

/// The text of `bytes`, line ends as `\n`.
pub(super) fn text(bytes: &[u8], warnings: &mut Vec<ImportWarning>) -> String {
    let text = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => UTF_16LE.decode_without_bom_handling(rest).0.into_owned(),
        [0xFE, 0xFF, rest @ ..] => UTF_16BE.decode_without_bom_handling(rest).0.into_owned(),
        _ => match std::str::from_utf8(bytes) {
            // Text has no zeros; UTF-16 has one in every plain letter.
            Ok(s) if !s.contains('\0') => s.to_owned(),
            utf8 => unmarked(bytes).unwrap_or_else(|| match utf8 {
                Ok(s) => s.to_owned(),
                Err(_) => {
                    warnings.push(ImportWarning::NotUtf8);
                    String::from_utf8_lossy(bytes).into_owned()
                }
            }),
        },
    };
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn unmarked(bytes: &[u8]) -> Option<String> {
    [GB18030, BIG5, UTF_16LE, UTF_16BE]
        .into_iter()
        .filter_map(|encoding: &'static Encoding| {
            let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
            // The start tells; the whole of a long file need not be counted.
            let likeness = likeness(&text)?;
            Some((likeness, text.into_owned()))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, text)| text)
}

/// The characters most of any Chinese page is made of, simplified and
/// traditional, with the marks between its sentences.
const COMMON: &str = "的一是不了在人有我他这那你她它们来到大小上下个中为说道也就要没去好看又都还和地得着过起手心里头天子时出会可生自然后面前开见年这這個們來為說還過頭時會後開見沒裡著麼么什，。、？！：；“”‘’…—「」『』《》";

/// How much of `text` that is not ASCII is common Chinese, 0 to 1; `None`
/// when it is no Chinese and no plain text at all.
fn likeness(text: &str) -> Option<f32> {
    let (mut wide, mut common, mut plain) = (0u32, 0u32, 0u32);
    for c in text.chars().take(20_000) {
        if c.is_ascii() {
            if c.is_ascii_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{0C}') {
                return None;
            }
            plain += 1;
        } else {
            wide += 1;
            common += u32::from(COMMON.contains(c));
        }
    }
    let share = common as f32 / wide.max(1) as f32;
    if wide == 0 {
        return (plain > 0).then_some(1.0);
    }
    (share >= 0.05).then_some(share)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLIFIED: &str = "　　雨下了一夜，天亮的时候才停。\r\n　　他站在门口，没有说话。";
    const TRADITIONAL: &str = "　　雨下了一夜，天亮的時候才停。\r\n　　他站在門口，沒有說話。";

    fn read(bytes: &[u8]) -> (String, Vec<ImportWarning>) {
        let mut warnings = Vec::new();
        (text(bytes, &mut warnings), warnings)
    }

    #[test]
    fn an_old_chinese_file_reads_as_it_was_written() {
        for (written, encoding) in [
            (SIMPLIFIED, GB18030),
            (TRADITIONAL, GB18030),
            (TRADITIONAL, BIG5),
        ] {
            let (bytes, _, lossy) = encoding.encode(written);
            assert!(!lossy);
            assert_eq!(
                read(&bytes),
                (written.replace("\r\n", "\n"), Vec::new()),
                "{}",
                encoding.name()
            );
        }
        for written in [SIMPLIFIED, TRADITIONAL, "Rain fell all night.\n"] {
            let units = || written.encode_utf16();
            let le: Vec<u8> = units().flat_map(u16::to_le_bytes).collect();
            let be: Vec<u8> = units().flat_map(u16::to_be_bytes).collect();
            for (bytes, mark) in [(le, [0xFF, 0xFE]), (be, [0xFE, 0xFF])] {
                let want = (written.replace("\r\n", "\n"), Vec::new());
                assert_eq!(read(&bytes), want);
                assert_eq!(read(&[&mark[..], &bytes].concat()), want);
            }
        }
    }

    /// Bytes that are valid GBK by chance and no Chinese are not made into
    /// rare characters: the reader says it does not know them.
    #[test]
    fn what_is_no_chinese_is_not_guessed() {
        let latin1 = b"Le caf\xE9 \xE9tait ferm\xE9.";
        assert_eq!(read(latin1).1, vec![ImportWarning::NotUtf8]);
        assert_eq!(read(b"a\xE9b").1, vec![ImportWarning::NotUtf8]);
        assert_eq!(read("雨，caf\u{e9}".as_bytes()).1, vec![]);
    }
}
