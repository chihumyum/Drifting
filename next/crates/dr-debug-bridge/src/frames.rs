//! Opt-in native draw timings, for measuring frames in an optimized build
//! driven through the bridge (the app's `frame-probe` feature, which also
//! turns on the bridge).
//!
//! With `DRIFTING_FRAME_LOG` naming a file that does not exist yet, every
//! window draw is written to it as one JSON line: when it began (Unix
//! microseconds), how long it took and how long each phase took
//! (`layout_us` is GPUI's request-layout phase: rendering views into
//! elements and asking for their layout). Each view whose own work in one
//! phase took at least GPUI's [`gpui::profiler::VIEW_TIMING_FLOOR`] (0.5 ms)
//! is written as a line of its own (`view`: the view's Rust type name).
//!
//! No prose, ids, paths or input are recorded. Like the bridge, never in a
//! release build: the bridge's gate and `cargo xtask check-binary` keep it
//! out, and an optimized build with this feature is for measuring only.
//! Docs: `docs/rust-rewrite/foundations/f8-testkit.md` 「调试桥」.

use std::{
    io::Write as _,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui::App;
use gpui::profiler::journal::{ForegroundEvent, ForegroundJournalEntry};

/// The variable naming the output file.
pub const LOG_VAR: &str = "DRIFTING_FRAME_LOG";

/// Starts writing draw timings when [`LOG_VAR`] is set. Once per process.
pub fn start(cx: &App) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    let Some(path) = std::env::var_os(LOG_VAR) else {
        return;
    };
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Ok(mut sink) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    else {
        log::warn!("frame probe: could not create its output");
        return;
    };
    gpui::profiler::set_trace_enabled(true);
    let mut collector = cx.foreground_journal().collector();
    std::thread::spawn(move || {
        loop {
            let drained = collector.collect_unseen();
            if drained.lost > 0 {
                let _ = writeln!(sink, "{{\"lost\":{}}}", drained.lost);
            }
            let (now, unix) = (Instant::now(), unix_micros());
            let at = |start: Instant| {
                unix.saturating_sub(now.saturating_duration_since(start).as_micros())
            };
            for entry in drained.entries {
                let ForegroundJournalEntry::Event(event) = entry else {
                    continue;
                };
                let _ = match event {
                    ForegroundEvent::Draw(frame) => writeln!(
                        sink,
                        "{{\"at_us\":{},\"draw_us\":{},\"layout_us\":{},\"prepaint_us\":{},\"paint_us\":{}}}",
                        at(frame.draw_start),
                        frame.draw_duration().as_micros(),
                        frame.phases.request_layout.as_micros(),
                        frame.phases.prepaint.as_micros(),
                        frame.phases.paint.as_micros(),
                    ),
                    ForegroundEvent::View(view) => writeln!(
                        sink,
                        "{{\"at_us\":{},\"view\":\"{}\",\"phase\":\"{}\",\"self_us\":{}}}",
                        at(view.start),
                        view.name,
                        view.phase.as_str(),
                        view.self_duration.as_micros(),
                    ),
                    _ => Ok(()),
                };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

fn unix_micros() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
}
