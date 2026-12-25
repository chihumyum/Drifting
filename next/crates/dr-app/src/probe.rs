//! Development probes, off unless asked for:
//!
//! - `DRIFTING_DEV_PROBE=<file>` appends one JSON object per line: the
//!   window's appearance when it opens and the first frame.
//!   `-` writes to stderr instead.
//! - `DRIFTING_DEV_EXIT_AFTER_FIRST_FRAME=1` quits right after the first frame,
//!   for `script/measure-startup-mac`.
//! - `DRIFTING_DEV_FRAMES=<seconds>` measures the frame rate where the app
//!   opens, three seconds in: that long with nothing to draw (how often the
//!   screen asks for a frame), then that long with the whole window drawn
//!   again for every frame. Told to `DRIFTING_DEV_PROBE`.
//!
//! The lines carry timings and appearance names only, never paths or text.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dr_ui::Theme;
use gpui::{App, Window};

pub const PROBE_ENV: &str = "DRIFTING_DEV_PROBE";
pub const EXIT_AFTER_FIRST_FRAME_ENV: &str = "DRIFTING_DEV_EXIT_AFTER_FIRST_FRAME";
pub const FRAMES_ENV: &str = "DRIFTING_DEV_FRAMES";

struct Probe {
    started: Instant,
    sink: Option<Sink>,
    exit_after_first_frame: bool,
}

enum Sink {
    Stderr,
    File(PathBuf),
}

static PROBE: OnceLock<Probe> = OnceLock::new();
static FIRST_FRAME_SEEN: AtomicBool = AtomicBool::new(false);

/// Call first thing in `main`, so timings count from there.
pub fn start() {
    let started = Instant::now();
    let sink = std::env::var_os(PROBE_ENV)
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value == "-" {
                Sink::Stderr
            } else {
                Sink::File(PathBuf::from(value))
            }
        });
    let exit_after_first_frame =
        std::env::var(EXIT_AFTER_FIRST_FRAME_ENV).is_ok_and(|value| value == "1");
    PROBE
        .set(Probe {
            started,
            sink,
            exit_after_first_frame,
        })
        .ok();
}

/// GPUI's platform (`gpui_platform::application()`) exists; AppKit has not
/// started launching yet.
pub fn platform_created() {
    emit("platform_created", &[]);
}

/// GPUI has finished launching (AppKit's `applicationDidFinishLaunching`) and
/// runs the app's setup closure.
pub fn app_ready() {
    emit("app_ready", &[]);
}

/// F3's workspace over the library is open (`took`: on its own thread,
/// alongside the app's launch).
pub fn library_opened(took: std::time::Duration) {
    emit(
        "library_opened",
        &[("open_us", Value::Int(took.as_micros() as u64))],
    );
}

/// dr-ui and the shell are installed (fonts, settings, shortcuts, menus);
/// the window is next.
pub fn shell_ready() {
    emit("shell_ready", &[]);
}

/// What a phone's screen can do, and whether the system is saving power,
/// which holds every app to half of it.
pub fn screen(most: u64, low_power: bool) {
    emit(
        "screen",
        &[
            ("frames_a_second", Value::Int(most)),
            ("low_power", Value::Int(low_power.into())),
        ],
    );
}

/// Records the window's starting appearance and schedules the first-frame
/// hook. GPUI runs `on_next_frame` callbacks right after a frame is drawn.
pub fn window_opened(window: &mut Window, cx: &mut App) {
    let appearance = Theme::of(window, cx).appearance;
    emit(
        "window_opened",
        &[("appearance", Value::Str(appearance.slug()))],
    );
    window.on_next_frame(|_, cx| first_frame_drawn(cx));
    let seconds = std::env::var(FRAMES_ENV)
        .ok()
        .and_then(|value| value.parse().ok());
    if let Some(seconds) = seconds {
        measure_frames(Duration::from_secs(seconds), window, cx);
    }
}

fn measure_frames(each: Duration, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            for (event, draws) in [("frames_asked", false), ("frames_drawn", true)] {
                let (tx, rx) = futures::channel::oneshot::channel();
                let frames = Frames {
                    each,
                    draws,
                    at: Vec::new(),
                    done: tx,
                };
                if cx.update(|window, _| next_frame(frames, window)).is_err() {
                    return;
                }
                let Ok(at) = rx.await else { return };
                emit(event, &frame_report(&at));
            }
        })
        .detach();
}

struct Frames {
    each: Duration,
    draws: bool,
    at: Vec<Instant>,
    done: futures::channel::oneshot::Sender<Vec<Instant>>,
}

fn next_frame(mut frames: Frames, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        frames.at.push(Instant::now());
        if frames.at[0].elapsed() >= frames.each {
            frames.done.send(frames.at).ok();
            return;
        }
        if frames.draws {
            window.refresh();
        }
        next_frame(frames, window);
    });
}

/// How many frames, and how far apart they were.
fn frame_report(at: &[Instant]) -> [(&'static str, Value); 5] {
    let mut apart: Vec<u64> = at
        .windows(2)
        .map(|two| (two[1] - two[0]).as_micros() as u64)
        .collect();
    apart.sort_unstable();
    let share = |of: usize| {
        let last = apart.len().saturating_sub(1);
        Value::Int(apart.get(last * of / 100).copied().unwrap_or_default())
    };
    [
        ("frames", Value::Int(at.len() as u64)),
        ("median_us", share(50)),
        ("p95_us", share(95)),
        ("p99_us", share(99)),
        ("longest_us", share(100)),
    ]
}

fn first_frame_drawn(cx: &mut App) {
    if FIRST_FRAME_SEEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default();
    emit("first_frame", &[("unix_ms", Value::Int(unix_ms))]);

    if PROBE
        .get()
        .is_some_and(|probe| probe.exit_after_first_frame)
    {
        cx.quit();
    }
}

enum Value {
    Str(&'static str),
    Int(u64),
}

fn emit(event: &str, fields: &[(&str, Value)]) {
    let Some(probe) = PROBE.get() else { return };
    let Some(sink) = &probe.sink else { return };
    let since_main_ms = probe.started.elapsed().as_secs_f64() * 1000.0;
    let mut line = format!("{{\"event\":\"{event}\",\"since_main_ms\":{since_main_ms:.1}");
    for (key, value) in fields {
        match value {
            Value::Str(text) => line.push_str(&format!(",\"{key}\":\"{text}\"")),
            Value::Int(number) => line.push_str(&format!(",\"{key}\":{number}")),
        }
    }
    line.push_str("}\n");
    let written = match sink {
        Sink::Stderr => std::io::stderr().write_all(line.as_bytes()),
        Sink::File(path) => OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(line.as_bytes())),
    };
    if let Err(error) = written {
        eprintln!("{PROBE_ENV}: {error}");
    }
}
