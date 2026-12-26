//! What Android remembers of how the app ended, as crash records.
//!
//! From Android 11 on the system keeps the last exits of an app
//! (`ApplicationExitInfo`); of a native crash, from Android 12 on, with its
//! own report, a protocol buffer (`tombstone.proto` in AOSP's debuggerd). Of
//! that only the signal, why the app aborted and the crashed thread's stack
//! are read ([`tombstone`]): it also holds registers, memory and the system
//! log, which are nobody's business.

use std::path::{Path, PathBuf};

use sentry::protocol::debugid::DebugId;
use sentry::protocol::{Addr, DebugImage, Frame, Stacktrace, SymbolicDebugImage};

use super::{
    CrashConfig, PanicRecord, new_id, pending_dir, read_json_files, sanitize, write_panic_record,
};

/// `ApplicationExitInfo.REASON_*`.
const NATIVE: i64 = 5;
const NOT_RESPONDING: i64 = 6;

/// A panic writes its own record and then aborts, which the system sees as
/// well: an exit this close to one is the same crash.
const SAME_CRASH_SECS: u64 = 10;
/// Of a long row of them the newest say enough.
const MOST: usize = 5;

/// One of the system's `ApplicationExitInfo`s, of a crash.
#[derive(Clone, Debug, Default)]
pub struct Exit {
    /// Milliseconds since the Unix epoch.
    pub when: u64,
    pub reason: i64,
    /// The signal, of a native crash.
    pub status: i64,
    pub description: Option<String>,
    /// The system's report, of a native crash.
    pub trace: Option<Vec<u8>>,
}

fn last_exit_file(crashes: &Path) -> PathBuf {
    crashes.join("last-exit")
}

/// When the newest exit handed to [`record_exits`] was; 0 before the first.
pub fn last_exit(config: &CrashConfig) -> u64 {
    config
        .crashes_dir
        .as_deref()
        .and_then(|crashes| std::fs::read_to_string(last_exit_file(crashes)).ok())
        .and_then(|when| when.trim().parse().ok())
        .unwrap_or(0)
}

/// Writes down the crashes the system saw since [`last_exit`], newest first
/// in `exits`. Call it before [`super::init`], which sends or deletes what is
/// written down. Returns how many were.
pub fn record_exits(config: &CrashConfig, exits: &[Exit]) -> usize {
    let (Some(crashes), Some(newest)) = (config.crashes_dir.as_deref(), exits.first()) else {
        return 0;
    };
    let panics: Vec<u64> = read_json_files::<PanicRecord>(&pending_dir(crashes))
        .into_iter()
        .filter_map(|(_, record)| Some(record?.occurred_at))
        .collect();
    let mut written = 0;
    for exit in exits.iter().take(MOST) {
        let at = exit.when / 1000;
        if panics.iter().any(|p| p.abs_diff(at) <= SAME_CRASH_SECS) {
            continue;
        }
        let record = record(config, exit);
        // The logs are not up yet; Android keeps what is printed.
        eprintln!(
            "the app ended before: {}, {} frames",
            record.system.as_deref().unwrap_or("?"),
            record.stacktrace.as_ref().map_or(0, |s| s.frames.len())
        );
        write_panic_record(crashes, &record);
        written += 1;
    }
    if std::fs::create_dir_all(crashes).is_ok() {
        std::fs::write(last_exit_file(crashes), newest.when.to_string()).ok();
    }
    written
}

fn record(config: &CrashConfig, exit: &Exit) -> PanicRecord {
    let report = exit
        .trace
        .as_deref()
        .and_then(tombstone::read)
        .unwrap_or_default();
    let system = match exit.reason {
        NATIVE => report
            .signal
            .clone()
            .unwrap_or_else(|| format!("signal {}", exit.status)),
        NOT_RESPONDING => "ANR".to_owned(),
        _ => "Java exception".to_owned(),
    };
    let message = report.abort.as_deref().or(exit.description.as_deref());
    let (stacktrace, debug_images) = stack(&report);
    PanicRecord {
        id: new_id(),
        occurred_at: exit.when / 1000,
        app_version: config.app_version.clone(),
        release: config.release.clone(),
        environment: config.environment.to_owned(),
        message: sanitize::message(message.unwrap_or("the system says no more")),
        location: None,
        thread: report.thread.clone(),
        stacktrace,
        debug_images,
        system: Some(system),
    }
}

/// The stack as Sentry takes it (the crash last), and the libraries in it,
/// which their symbols are found by.
fn stack(report: &tombstone::Report) -> (Option<Stacktrace>, Vec<DebugImage>) {
    let mut images: Vec<SymbolicDebugImage> = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    for frame in report.frames.iter().rev() {
        // Where it is installed changes with every update.
        let name = frame.file.rsplit_once('!').map_or_else(
            || frame.file.clone(),
            |(_, library)| library.trim_start_matches('/').to_owned(),
        );
        let start = frame.pc.saturating_sub(frame.rel_pc);
        let size = (frame.rel_pc | 0xfff) + 1;
        match images.iter_mut().find(|i| i.image_addr.0 == start) {
            Some(known) => known.image_size = known.image_size.max(size),
            None => images.extend(image(&name, &frame.build_id, start, size)),
        }
        frames.push(Frame {
            function: (!frame.function.is_empty()).then(|| frame.function.clone()),
            package: Some(name),
            instruction_addr: Some(Addr(frame.pc)),
            image_addr: Some(Addr(start)),
            ..Default::default()
        });
    }
    let stack = (!frames.is_empty()).then(|| Stacktrace {
        frames,
        ..Default::default()
    });
    let images = images.into_iter().map(DebugImage::Symbolic).collect();
    (stack, images)
}

fn image(name: &str, build_id: &str, start: u64, size: u64) -> Option<SymbolicDebugImage> {
    let id: Vec<u8> = (0..build_id.len() / 2)
        .map(|i| u8::from_str_radix(build_id.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    let mut guid = [0; 16];
    let known = id.len().min(16);
    guid[..known].copy_from_slice(&id[..known]);
    Some(SymbolicDebugImage {
        name: name.to_owned(),
        arch: None,
        image_addr: Addr(start),
        image_size: size,
        image_vmaddr: Addr(0),
        id: (known > 0)
            .then(|| DebugId::from_guid_age(&guid, 0).ok())
            .flatten()?,
        code_id: build_id.parse().ok(),
        debug_file: None,
    })
}

/// The few fields of the system's report that are read.
mod tombstone {
    #[derive(Debug, Default)]
    pub struct Report {
        pub signal: Option<String>,
        pub abort: Option<String>,
        pub thread: Option<String>,
        /// The crashed thread's, the crash first.
        pub frames: Vec<Frame>,
    }

    #[derive(Debug, Default)]
    pub struct Frame {
        pub rel_pc: u64,
        pub pc: u64,
        pub function: String,
        pub file: String,
        pub build_id: String,
    }

    enum Value<'a> {
        Number(u64),
        Bytes(&'a [u8]),
    }

    impl Value<'_> {
        fn text(&self) -> String {
            match self {
                Value::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                Value::Number(_) => String::new(),
            }
        }

        fn number(&self) -> u64 {
            match self {
                Value::Number(n) => *n,
                Value::Bytes(_) => 0,
            }
        }
    }

    fn number(from: &mut &[u8]) -> Option<u64> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = from.split_first()?;
            *from = rest;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    /// The fields of a message, by number; `None` when it is none.
    fn fields(mut from: &[u8]) -> Option<Vec<(u64, Value<'_>)>> {
        let mut fields = Vec::new();
        while !from.is_empty() {
            let tag = number(&mut from)?;
            let value = match tag & 7 {
                0 => Value::Number(number(&mut from)?),
                wire => {
                    let long = match wire {
                        1 => 8,
                        2 => usize::try_from(number(&mut from)?).ok()?,
                        5 => 4,
                        _ => return None,
                    };
                    let (bytes, rest) = from.split_at_checked(long)?;
                    from = rest;
                    Value::Bytes(bytes)
                }
            };
            fields.push((tag >> 3, value));
        }
        Some(fields)
    }

    fn frame(from: &[u8]) -> Option<Frame> {
        let mut frame = Frame::default();
        for (field, value) in fields(from)? {
            match field {
                1 => frame.rel_pc = value.number(),
                2 => frame.pc = value.number(),
                4 => frame.function = value.text(),
                6 => frame.file = value.text(),
                8 => frame.build_id = value.text(),
                _ => {}
            }
        }
        Some(frame)
    }

    pub fn read(from: &[u8]) -> Option<Report> {
        let mut report = Report::default();
        let mut crashed = 0;
        let mut threads = Vec::new();
        for (field, value) in fields(from)? {
            match (field, &value) {
                (6, _) => crashed = value.number(),
                (10, Value::Bytes(signal)) => {
                    let name = fields(signal)?.into_iter().find(|(field, _)| *field == 2);
                    report.signal = name.map(|(_, name)| name.text());
                }
                (14, _) => report.abort = Some(value.text()).filter(|text| !text.is_empty()),
                (16, Value::Bytes(entry)) => threads.push(*entry),
                _ => {}
            }
        }
        for entry in threads {
            let entry = fields(entry)?;
            let is = |want| entry.iter().find(|(field, _)| *field == want);
            if is(1).map_or(0, |(_, id)| id.number()) != crashed {
                continue;
            }
            let Some((_, Value::Bytes(thread))) = is(2) else {
                continue;
            };
            for (field, value) in fields(thread)? {
                match (field, &value) {
                    (2, _) => report.thread = Some(value.text()),
                    (4, Value::Bytes(from)) => report.frames.push(frame(from)?),
                    _ => {}
                }
            }
        }
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crash::{CrashKind, panic_event, scrub};
    use crate::identity::Channel;

    fn config(dir: &Path) -> CrashConfig {
        CrashConfig {
            dsn: None,
            channel: Channel::Development,
            consent: false,
            dev_opt_in: false,
            crashes_dir: Some(dir.to_owned()),
            release: "drifting@0.2.0".into(),
            app_version: "0.2.0".into(),
            environment: "development",
            build_commit: None,
        }
    }

    fn varint(mut n: u64, out: &mut Vec<u8>) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }

    fn num(field: u64, n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        varint(field << 3, &mut out);
        varint(n, &mut out);
        out
    }

    fn bytes(field: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        varint(field << 3 | 2, &mut out);
        varint(body.len() as u64, &mut out);
        out.extend(body);
        out
    }

    fn frame(rel: u64, start: u64, function: &str, file: &str) -> Vec<u8> {
        let build = "0123456789abcdef0123456789abcdef01234567";
        let parts = [
            num(1, rel),
            num(2, start + rel),
            num(3, 0x7f00_0000),
            bytes(4, function.as_bytes()),
            bytes(6, file.as_bytes()),
            bytes(8, build.as_bytes()),
        ];
        bytes(4, &parts.concat())
    }

    fn thread(id: u64, name: &str, frames: &[Vec<u8>]) -> Vec<u8> {
        // A dump of memory near a register, which is not to be read.
        let memory = bytes(5, &bytes(4, "secret-in-memory".as_bytes()));
        let body = [bytes(2, name.as_bytes()), frames.concat(), memory].concat();
        bytes(16, &[num(1, id), bytes(2, &body)].concat())
    }

    fn report() -> Vec<u8> {
        let ours =
            "/data/app/~~aGVsbG8==/cc.drifting.next.dev-d29ybGQ==/base.apk!libdrifting_android.so";
        [
            num(1, 1),
            num(5, 24183),
            num(6, 24190),
            thread(24183, "main", &[frame(1, 2, "epoll", "/libc.so")]),
            thread(
                24190,
                "drifting",
                &[
                    frame(0x1234, 0x7000_0000, "abort", "/apex/lib64/libc.so"),
                    frame(0x56_7890, 0x6000_0000, "", ours),
                    frame(0x10, 0x6000_0000, "android_main", ours),
                ],
            ),
            bytes(
                10,
                &[num(1, 6), bytes(2, b"SIGABRT"), num(3, u64::MAX)].concat(),
            ),
            bytes(14, b"Vulkan lost the device at /data/user/0/x"),
            bytes(18, b"the system log"),
        ]
        .concat()
    }

    fn native(when: u64, trace: Option<Vec<u8>>) -> Exit {
        Exit {
            when,
            reason: NATIVE,
            status: 11,
            description: Some("crash".into()),
            trace,
        }
    }

    fn recorded(dir: &Path) -> Vec<PanicRecord> {
        read_json_files::<PanicRecord>(&pending_dir(dir))
            .into_iter()
            .map(|(_, record)| record.unwrap())
            .collect()
    }

    #[test]
    fn a_native_crash_is_the_signal_and_the_crashed_threads_stack() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        assert_eq!(last_exit(&config), 0);
        let exit = native(1_798_000_000_123, Some(report()));
        assert_eq!(record_exits(&config, &[exit]), 1);
        assert_eq!(last_exit(&config), 1_798_000_000_123);
        let record = recorded(dir.path()).remove(0);
        assert_eq!(record.kind(), CrashKind::Native);
        assert_eq!(record.system.as_deref(), Some("SIGABRT"));
        assert_eq!(record.thread.as_deref(), Some("drifting"));
        assert_eq!(record.occurred_at, 1_798_000_000);
        assert!(record.message.starts_with("Vulkan lost the device"));
        let frames = &record.stacktrace.as_ref().unwrap().frames;
        // The crash last, and where the app is installed left out.
        let libraries: Vec<_> = frames.iter().map(|f| f.package.as_deref()).collect();
        assert_eq!(
            libraries,
            [
                Some("libdrifting_android.so"),
                Some("libdrifting_android.so"),
                Some("/apex/lib64/libc.so")
            ]
        );
        assert_eq!(frames[0].function.as_deref(), Some("android_main"));
        assert_eq!(frames[1].function, None);
        assert_eq!(record.debug_images.len(), 2);
        let DebugImage::Symbolic(ours) = &record.debug_images[0] else {
            panic!("another kind of image");
        };
        assert_eq!(ours.image_addr, Addr(0x6000_0000));
        assert_eq!(ours.image_size, 0x56_8000);
        assert_eq!(ours.id.to_string(), "67452301-ab89-efcd-0123-456789abcdef");
        let sent = serde_json::to_string(&scrub(panic_event(&record))).unwrap();
        assert!(sent.contains("SIGABRT"));
        for kept_back in ["secret-in-memory", "the system log", "aGVsbG8"] {
            assert!(!sent.contains(kept_back), "{kept_back}");
        }
    }

    #[test]
    fn without_a_report_the_signal_is_said_and_a_broken_one_ends_nothing() {
        for trace in [None, Some(vec![0xff; 40]), Some(report()[..90].to_vec())] {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(record_exits(&config(dir.path()), &[native(5000, trace)]), 1);
            let record = recorded(dir.path()).remove(0);
            assert_eq!(record.system.as_deref(), Some("signal 11"));
            assert_eq!(record.message, "crash");
        }
    }

    /// A panic aborts, and the system sees that too.
    #[test]
    fn a_panic_that_wrote_its_own_record_is_not_told_twice() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let mut panic = record(&config, &native(100_000, None));
        panic.system = None;
        write_panic_record(dir.path(), &panic);
        let exits = [native(900_000, None), native(101_500, None)];
        assert_eq!(record_exits(&config, &exits), 1);
        assert_eq!(recorded(dir.path()).len(), 2);
    }
}
