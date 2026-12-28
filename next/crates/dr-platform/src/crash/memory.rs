//! What names the author is taken out of a native crash's memory snapshot
//! (the minidump) before it leaves the computer.
//!
//! The snapshot copies the threads' stacks. At the top of the first one the
//! system leaves the program's path, its arguments and every environment
//! variable it was started with: from a terminal that is whatever the author
//! exported there, keys included. The list of loaded programs names the
//! App's folder, which can be under the author's home folder.
//!
//! [`Known::erase`] overwrites all of that in place with `*`, so the sizes
//! and offsets of the snapshot stay as they are and Sentry reads it as
//! before. Text is looked for as UTF-8 and as UTF-16.

use std::ffi::OsString;

const BLANK: u8 = b'*';

/// What the crash reporter knows of the App that crashed: it runs as the
/// same user, with the same arguments and environment.
#[derive(Default)]
pub(super) struct Known {
    /// Erased wherever they stand.
    texts: Vec<String>,
    /// Erased where they stand as a word: a short name is part of many.
    names: Vec<String>,
}

impl Known {
    pub(super) fn of_this_process() -> Self {
        let mut names: Vec<OsString> = ["USER", "LOGNAME", "USERNAME"]
            .iter()
            .filter_map(std::env::var_os)
            .collect();
        names.extend(dirs::home_dir().and_then(|home| Some(home.file_name()?.to_owned())));
        Self::new(
            std::env::vars_os().map(|(_, value)| value),
            std::env::args_os().skip(1),
            names,
        )
    }

    fn new(
        values: impl IntoIterator<Item = OsString>,
        arguments: impl IntoIterator<Item = OsString>,
        names: impl IntoIterator<Item = OsString>,
    ) -> Self {
        let text = |value: OsString| value.into_string().ok();
        let least = |text: &String, characters: usize| text.chars().count() >= characters;
        // A short value is part of too much else, and a system folder of
        // the path of every loaded library. The environment is erased whole
        // where it stands either way; this is for copies made of it.
        let mut texts: Vec<String> = values
            .into_iter()
            .filter_map(text)
            .filter(|value| least(value, 8) && !is_system_folder(value))
            .collect();
        texts.extend(
            arguments
                .into_iter()
                .filter_map(text)
                .filter(|value| least(value, 4)),
        );
        Known {
            texts,
            names: names
                .into_iter()
                .filter_map(text)
                .filter(|name| least(name, if name.is_ascii() { 3 } else { 2 }))
                .collect(),
        }
    }

    pub(super) fn erase(&self, snapshot: &mut [u8]) {
        self.erase_as(&mut Text::utf8(snapshot));
        // Text in memory starts at an even address, which can be an odd
        // place in the file.
        for start in 0..2 {
            self.erase_as(&mut Text::utf16(snapshot, start));
        }
    }

    fn erase_as(&self, text: &mut Text<'_>) {
        let wanted: Vec<(Vec<u16>, bool)> = self
            .texts
            .iter()
            .map(|t| (text.units_of(t), false))
            .chain(self.names.iter().map(|t| (text.units_of(t), true)))
            .collect();
        // Which of them start with a unit, by its low byte.
        let mut starting: Vec<Vec<usize>> = vec![Vec::new(); 256];
        for (i, (units, _)) in wanted.iter().enumerate() {
            starting[usize::from(units[0] as u8)].push(i);
        }

        let mut at = 0;
        while at < text.len() {
            let unit = text.at(at);
            if unit != 0
                && (at == 0 || text.at(at - 1) == 0)
                && let Some(end) = environment_variable(text, at)
            {
                text.blank(at, end);
                at = end;
                continue;
            }
            if let Some(end) = user_folder(text, at) {
                text.blank(at, end);
                at = end;
                continue;
            }
            for &i in &starting[usize::from(unit as u8)] {
                let (units, word) = &wanted[i];
                let end = at + units.len();
                if text.holds(at, units)
                    && (!word
                        || ((at == 0 || !is_word(text.at(at - 1)))
                            && (end >= text.len() || !is_word(text.at(end)))))
                {
                    text.blank(at, end);
                    break;
                }
            }
            at += 1;
        }
    }
}

/// `C:\Windows` and its like, one folder.
fn is_system_folder(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["c:\\windows", "c:\\program", "/usr/", "/opt/", "/system/"]
        .iter()
        .any(|start| value.starts_with(start))
        && !value.contains(';')
        && !value.contains(":/")
}

/// The end of the `NAME=value` that starts at `at` and runs to a zero.
fn environment_variable(text: &Text<'_>, at: usize) -> Option<usize> {
    const LONGEST_NAME: usize = 256;
    let mut i = at;
    loop {
        match text.unit(i)? {
            0x3D if i - at >= 2 => break,
            0x21..=0x3C | 0x3E..=0x7E if i - at < LONGEST_NAME => i += 1,
            _ => return None,
        }
    }
    loop {
        match text.unit(i) {
            // A value may hold line breaks (a key in PEM does).
            Some(0x20.. | 0x09 | 0x0A | 0x0D | 0x1B) => i += 1,
            Some(0) | None => return Some(i),
            Some(_) => return None,
        }
    }
}

/// The end of the user's name when it starts at `at`, right below a folder
/// `Users` or `home`.
fn user_folder(text: &Text<'_>, at: usize) -> Option<usize> {
    let separator = |unit: u16| unit == u16::from(b'/') || unit == u16::from(b'\\');
    let before = text.at(at.checked_sub(1)?);
    if !separator(before) {
        return None;
    }
    let under = |folder: &[u8]| {
        at.checked_sub(folder.len() + 2).is_some_and(|start| {
            separator(text.at(start))
                && folder.iter().enumerate().all(|(i, letter)| {
                    u8::try_from(text.at(start + 1 + i))
                        .is_ok_and(|unit| unit.eq_ignore_ascii_case(letter))
                })
        })
    };
    if !under(b"users") && !under(b"home") {
        return None;
    }
    let mut end = at;
    while let Some(unit) = text.unit(end)
        && unit >= 0x20
        && !separator(unit)
    {
        end += 1;
    }
    (end > at).then_some(end)
}

fn is_word(unit: u16) -> bool {
    unit >= 0x80 || u8::try_from(unit).is_ok_and(|b| b.is_ascii_alphanumeric())
}

/// The snapshot read as text: its bytes, or its UTF-16 units.
struct Text<'a> {
    bytes: &'a mut [u8],
    wide: bool,
}

impl<'a> Text<'a> {
    fn utf8(bytes: &'a mut [u8]) -> Self {
        Text { bytes, wide: false }
    }

    fn utf16(bytes: &'a mut [u8], start: usize) -> Self {
        let start = start.min(bytes.len());
        Text {
            bytes: &mut bytes[start..],
            wide: true,
        }
    }

    fn len(&self) -> usize {
        self.bytes.len() / if self.wide { 2 } else { 1 }
    }

    fn at(&self, i: usize) -> u16 {
        if self.wide {
            u16::from_le_bytes([self.bytes[2 * i], self.bytes[2 * i + 1]])
        } else {
            u16::from(self.bytes[i])
        }
    }

    fn unit(&self, i: usize) -> Option<u16> {
        (i < self.len()).then(|| self.at(i))
    }

    fn holds(&self, at: usize, units: &[u16]) -> bool {
        at + units.len() <= self.len()
            && units.iter().enumerate().all(|(i, u)| self.at(at + i) == *u)
    }

    fn units_of(&self, text: &str) -> Vec<u16> {
        if self.wide {
            text.encode_utf16().collect()
        } else {
            text.bytes().map(u16::from).collect()
        }
    }

    fn blank(&mut self, from: usize, to: usize) {
        for i in from..to {
            if self.wide {
                self.bytes[2 * i] = BLANK;
                self.bytes[2 * i + 1] = 0;
            } else {
                self.bytes[i] = BLANK;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        let own = |texts: &[&str]| texts.iter().map(OsString::from).collect::<Vec<_>>();
        Known::new(
            own(&[
                "synthetic-key-0123456789",
                "1",
                "C:\\WINDOWS",
                "/opt/homebrew",
            ]),
            own(&["drifting://auth?code=abc", "-v"]),
            own(&["linda", "雨声"]),
        )
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn holds(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    /// What the system leaves above the first thread's stack, and what is
    /// around it: the environment, arguments and names go, the numbers and
    /// the names of the libraries stay, and nothing moves.
    #[test]
    fn a_snapshot_keeps_its_shape_and_loses_whose_it_is() {
        let private = [
            "executable_path=/Users/example/Apps/Drifting.app/Contents/MacOS/Drifting",
            "SYNTHETIC_API_KEY=synthetic-key-0123456789",
            "HOME=/Users/example/",
            "npm_config_//registry.example/:_token=abc",
            "PEM=-----BEGIN-----\nMIIE\n-----END-----",
            "drifting://auth?code=abc",
            "copied: synthetic-key-0123456789",
            "/Volumes/Work/linda/notes",
            "C:\\Users\\雨声\\AppData\\Local\\Drifting\\Drifting.exe",
            "/home/someone-else/.config",
        ];
        let kept = [
            "/usr/lib/libobjc.A.dylib",
            "C:\\WINDOWS\\System32\\ntdll.dll",
            "/opt/homebrew/lib/libz.dylib",
            "melinda-font-loader",
            "雨声里",
            "a == b",
        ];
        for wide in [false, true] {
            for start in 0..2 {
                let encode = |text: &str| if wide { utf16(text) } else { text.into() };
                let zero = if wide { &[0u8, 0][..] } else { &[0u8][..] };
                let mut snapshot = vec![0; start];
                // Numbers, as a stack is full of them.
                snapshot.extend((0..64u32).flat_map(|n| (n * 0x0101_0301).to_le_bytes()));
                snapshot.extend([0; 4]);
                for text in private.iter().chain(&kept) {
                    snapshot.extend(encode(text));
                    snapshot.extend(zero);
                }
                let before = snapshot.clone();
                known().erase(&mut snapshot);

                assert_eq!(snapshot.len(), before.len());
                assert_eq!(snapshot[..start + 260], before[..start + 260]);
                for gone in [
                    "example/",
                    "linda/",
                    "linda\0",
                    "synthetic",
                    "SYNTHETIC",
                    "token",
                    "MIIE",
                    "code=abc",
                    "雨声\\",
                    "someone",
                ] {
                    assert!(!holds(&snapshot, &encode(gone)), "{gone} (wide: {wide})");
                }
                for text in kept {
                    assert!(holds(&snapshot, &encode(text)), "{text} (wide: {wide})");
                }
                for rest in ["/notes", "\\AppData\\Local\\Drifting\\Drifting.exe"] {
                    assert!(holds(&snapshot, &encode(rest)), "{rest} (wide: {wide})");
                }
            }
        }
    }

    #[test]
    fn a_text_that_the_end_cuts_is_still_erased() {
        let mut snapshot = b"\0/home/someone".to_vec();
        known().erase(&mut snapshot);
        assert_eq!(snapshot, b"\0/home/*******");
        let mut snapshot = b"\0KEY=synth".to_vec();
        known().erase(&mut snapshot);
        assert_eq!(snapshot, b"\0*********");
        known().erase(&mut []);
        known().erase(&mut [0x41]);
    }
}
