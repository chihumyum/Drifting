//! What was painted this frame, for hit testing, vertical movement and the
//! input method's candidate window.

use std::{collections::HashMap, rc::Rc};

use gpui::{Bounds, Font, Pixels, Point, SharedString, TextRun, Window};

use super::decor::DecorationKey;
use crate::layout::{ProseLayout, RowSetting, shape_set};

/// Maximum cached paragraph layouts retained per editor across frames.
const MAX_LAYOUT_CACHE: usize = 512;

struct CachedLayout {
    rev: u64,
    text: SharedString,
    runs: Vec<(usize, Font)>,
    font_size_bits: u32,
    wrap_width_bits: u32,
    setting: RowSetting,
    layout: Rc<ProseLayout>,
    last_tick: u64,
}

/// Bounded frame-to-frame cache of shaped & broken [`ProseLayout`]s so
/// scrolling (and editing unrelated paragraphs) reuses row breaks, punctuation
/// squeezing and justification without redoing them every frame.
#[derive(Default)]
pub struct LayoutCache {
    tick: u64,
    entries: HashMap<(usize, usize), CachedLayout>,
}

impl LayoutCache {
    #[allow(clippy::too_many_arguments)]
    pub fn get_or_shape(
        &mut self,
        chapter: usize,
        line: usize,
        rev: u64,
        text: &SharedString,
        font_size: Pixels,
        runs: &[TextRun],
        wrap_width: Pixels,
        setting: RowSetting,
        window: &mut Window,
    ) -> Rc<ProseLayout> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let font_size_bits = f32::from(font_size).to_bits();
        let wrap_width_bits = f32::from(wrap_width).to_bits();
        if let Some(entry) = self.entries.get_mut(&(chapter, line))
            && entry.rev == rev
            && entry.font_size_bits == font_size_bits
            && entry.wrap_width_bits == wrap_width_bits
            && entry.setting == setting
            && entry.text == *text
            && entry.runs.len() == runs.len()
            && entry
                .runs
                .iter()
                .zip(runs)
                .all(|((len, font), run)| *len == run.len && *font == run.font)
        {
            entry.last_tick = tick;
            return entry.layout.clone();
        }
        let layout = Rc::new(shape_set(
            text, font_size, runs, wrap_width, setting, window,
        ));
        if self.entries.len() >= MAX_LAYOUT_CACHE {
            let cutoff = tick.saturating_sub((MAX_LAYOUT_CACHE / 2) as u64);
            self.entries.retain(|_, v| v.last_tick > cutoff);
            if self.entries.len() >= MAX_LAYOUT_CACHE {
                self.entries.clear();
            }
        }
        self.entries.insert(
            (chapter, line),
            CachedLayout {
                rev,
                text: text.clone(),
                runs: runs.iter().map(|r| (r.len, r.font.clone())).collect(),
                font_size_bits,
                wrap_width_bits,
                setting,
                layout: layout.clone(),
                last_tick: tick,
            },
        );
        layout
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// The composition shown inside a paragraph, in display-text bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompSpan {
    /// Where the marked text starts.
    pub at: usize,
    /// Length of the marked text.
    pub len: usize,
    /// Length of committed text hidden behind it (a replaced selection).
    pub replaced: usize,
}

impl CompSpan {
    /// Display byte → byte in the committed line text.
    pub fn to_line_byte(&self, display: usize) -> usize {
        if display <= self.at {
            display
        } else if display < self.at + self.len {
            self.at
        } else {
            display - self.len + self.replaced
        }
    }
}

/// A paragraph as it was painted this frame.
#[derive(Clone)]
pub struct PaintedLine {
    pub chapter: usize,
    pub line: usize,
    pub rev: u64,
    pub text: SharedString,
    pub bounds: Bounds<Pixels>,
    pub origin: Point<Pixels>,
    pub layout: Rc<ProseLayout>,
    pub line_height: Pixels,
    pub comp: Option<CompSpan>,
}

/// A decoration's part of a paragraph as it was painted this frame.
#[derive(Clone, Debug)]
pub struct PaintedDecoration {
    pub chapter: usize,
    pub line: usize,
    pub key: DecorationKey,
    /// Window bounds of the words it covers, one per visual row (a wash
    /// reaches a little past them).
    pub boxes: Vec<Bounds<Pixels>>,
    /// The stroke's alpha this frame; for an ink, how far its colour is in.
    pub alpha: f32,
    /// How much of a stroke being drawn along its rows is down.
    pub drawn: Option<f32>,
}

#[derive(Default)]
pub struct FrameCache {
    pub lines: Vec<PaintedLine>,
    /// The rows of the frame before, while this one is laid out: `lines` is
    /// empty from the editor's render to its paint, and with a screen reader
    /// on what is drawn over the page renders in between.
    pub last_rows: Vec<Bounds<Pixels>>,
    /// Paragraphs laid out this frame, recorded in prepaint (before the
    /// editor's accessibility children are built); cleared each render.
    pub prepainted: Vec<PaintedLine>,
    /// Decorations painted this frame (for placing things next to them, and
    /// for tests).
    pub decorations: Vec<PaintedDecoration>,
    /// What the page is to bring into sight once this frame is painted.
    pub wanted: Option<Bounds<Pixels>>,
}

impl FrameCache {
    pub fn get(&self, chapter: usize, line: usize) -> Option<&PaintedLine> {
        self.lines
            .iter()
            .find(|painted| painted.chapter == chapter && painted.line == line)
    }
}
