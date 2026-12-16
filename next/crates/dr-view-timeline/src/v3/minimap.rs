//! Header minimap for the v3 bottom timeline: a miniature 2D overview of all
//! lanes, placed entries, and scale pins, overlaid with a floating viewport
//! frame that tracks horizontal/vertical scrolling and zoom and can be clicked
//! or dragged to pan the timeline in both axes.

use super::model;
use dr_ui::tokens::{Palette, Rgb};
use gpui::{Bounds, Pixels, Point, point, px, size};

/// Inner padding inside the minimap well around the projected tracks.
pub const MINIMAP_INSET: f32 = 2.0;
/// Skip painting miniature contents if the header middle shrinks below this width.
pub const MIN_RENDER_WIDTH: f32 = 48.0;
/// Minimum rendered width of the floating viewport frame (so it stays grabbable).
pub const MIN_VIEWPORT_W: f32 = 12.0;
/// Minimum rendered height of the floating viewport frame (so it stays legible).
pub const MIN_VIEWPORT_H: f32 = 7.0;
/// Minimum rendered width of a miniature clip bar.
pub const MIN_CLIP_W: f32 = 2.0;
/// Comfortable max width of the centered minimap in docked bar mode.
pub const BAR_MAX_W: f32 = 380.0;
/// Comfortable max width of the centered minimap in filled bottom mode.
pub const FILLED_MAX_W: f32 = 520.0;

/// Pure geometry of the timeline's 2D world and visible viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapMetrics {
    pub scale_min: f64,
    pub unit: f32,
    pub lane_h: f32,
    pub lane_count: usize,
    pub total_w: f32,
    pub total_h: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub max_scroll_x: f32,
    pub max_scroll_y: f32,
}

/// Rectangle in local minimap inner coordinates (`0..inner_w`, `0..inner_h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl MinimapRect {
    pub fn contains(self, lx: f32, ly: f32) -> bool {
        lx >= self.x && lx <= self.x + self.w && ly >= self.y && ly <= self.y + self.h
    }
}

/// Active pointer drag on the minimap viewport frame.
#[derive(Clone, Copy, Debug)]
pub struct MinimapDrag {
    /// Pointer offset from the floating viewport frame's top-left corner.
    pub grab_x: f32,
    pub grab_y: f32,
}

/// Paint-ready clip entry for the minimap canvas.
#[derive(Clone, Copy, Debug)]
pub struct MinimapClip {
    pub lane_idx: usize,
    pub at: f64,
    pub span: f64,
    pub color: Rgb,
    pub active: bool,
}

/// Paint-ready pin guide for the minimap canvas.
#[derive(Clone, Copy, Debug)]
pub struct MinimapPin {
    pub at: f64,
    pub color: Rgb,
}

/// Complete snapshot painted by the minimap canvas in one pass.
#[derive(Clone)]
pub struct MinimapScene {
    pub metrics: MinimapMetrics,
    pub lane_colors: Vec<Rgb>,
    pub clips: Vec<MinimapClip>,
    pub pins: Vec<MinimapPin>,
    pub dragging: bool,
}

impl MinimapMetrics {
    /// Projects the currently visible timeline viewport into local minimap
    /// inner coordinates (`0..inner_w`, `0..inner_h`).
    pub fn viewport_rect(&self, inner_w: f32, inner_h: f32) -> MinimapRect {
        let inner_w = inner_w.max(1.0);
        let inner_h = inner_h.max(1.0);
        let total_w = self.total_w.max(1.0);
        let total_h = self.total_h.max(1.0);

        let raw_w = (self.viewport_w / total_w) * inner_w;
        let vw = raw_w.clamp(MIN_VIEWPORT_W.min(inner_w), inner_w);
        let travel_x = (inner_w - vw).max(0.0);
        let frac_x = if self.max_scroll_x > 0.5 {
            (self.scroll_x / self.max_scroll_x).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vx = travel_x * frac_x;

        let raw_h = (self.viewport_h / total_h) * inner_h;
        let vh = raw_h.clamp(MIN_VIEWPORT_H.min(inner_h), inner_h);
        let travel_y = (inner_h - vh).max(0.0);
        let frac_y = if self.max_scroll_y > 0.5 {
            (self.scroll_y / self.max_scroll_y).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vy = travel_y * frac_y;

        MinimapRect {
            x: vx,
            y: vy,
            w: vw,
            h: vh,
        }
    }

    /// Maps a desired floating viewport origin `(target_vx, target_vy)` in
    /// local minimap inner coordinates back to `(scroll_x, scroll_y)` in
    /// timeline scroll pixels.
    pub fn scroll_for_viewport_origin(
        &self,
        target_vx: f32,
        target_vy: f32,
        inner_w: f32,
        inner_h: f32,
    ) -> (f32, f32) {
        let vp = self.viewport_rect(inner_w, inner_h);
        let travel_x = (inner_w.max(1.0) - vp.w).max(0.0);
        let travel_y = (inner_h.max(1.0) - vp.h).max(0.0);

        let next_x = if travel_x > 0.5 && self.max_scroll_x > 0.5 {
            (target_vx / travel_x).clamp(0.0, 1.0) * self.max_scroll_x
        } else {
            0.0
        };
        let next_y = if travel_y > 0.5 && self.max_scroll_y > 0.5 {
            (target_vy / travel_y).clamp(0.0, 1.0) * self.max_scroll_y
        } else {
            0.0
        };
        (next_x, next_y)
    }

    /// Projects a single placed entry onto the minimap inner coordinate space.
    pub fn clip_rect(
        &self,
        lane_idx: usize,
        at: f64,
        span: f64,
        inner_w: f32,
        inner_h: f32,
    ) -> MinimapRect {
        let total_w = self.total_w.max(1.0);
        let total_h = self.total_h.max(1.0);
        let world_x = ((at - self.scale_min) as f32 * self.unit).max(0.0);
        let world_w = (span.max(0.25) as f32 * self.unit).max(1.0);
        let rx = (world_x / total_w) * inner_w;
        let rw = ((world_w / total_w) * inner_w)
            .max(MIN_CLIP_W)
            .min((inner_w - rx).max(0.0));

        let band_top = (lane_idx as f32 * self.lane_h / total_h) * inner_h;
        let band_h = (self.lane_h / total_h) * inner_h;
        let rh = (band_h * 0.68).clamp(1.5, 5.5).min(band_h.max(1.5));
        let ry = band_top + (band_h - rh) * 0.5;

        MinimapRect {
            x: rx,
            y: ry,
            w: rw,
            h: rh,
        }
    }

    /// Projects a scale pin's `at` coordinate to a local X inside `0..inner_w`.
    pub fn pin_x(&self, at: f64, inner_w: f32) -> f32 {
        let total_w = self.total_w.max(1.0);
        let world_x = (at - self.scale_min) as f32 * self.unit;
        ((world_x / total_w) * inner_w).clamp(0.0, inner_w)
    }

    /// Projects a lane row's vertical band `(top, height)` inside `0..inner_h`.
    pub fn lane_band(&self, lane_idx: usize, inner_h: f32) -> (f32, f32) {
        let total_h = self.total_h.max(1.0);
        let top = (lane_idx as f32 * self.lane_h / total_h) * inner_h;
        let h = (self.lane_h / total_h) * inner_h;
        (top, h)
    }
}

/// Converts a window pointer position to local coordinates inside the minimap's
/// inner drawing rectangle (`bounds` inset by [`MINIMAP_INSET`]).
pub fn inner_coords(bounds: Bounds<Pixels>, position: Point<Pixels>) -> (f32, f32, f32, f32) {
    let inner_w = (f32::from(bounds.size.width) - 2.0 * MINIMAP_INSET).max(1.0);
    let inner_h = (f32::from(bounds.size.height) - 2.0 * MINIMAP_INSET).max(1.0);
    let lx = f32::from(position.x - bounds.origin.x) - MINIMAP_INSET;
    let ly = f32::from(position.y - bounds.origin.y) - MINIMAP_INSET;
    (lx, ly, inner_w, inner_h)
}

/// Paints the miniature lanes, pins, clips, outside-viewport veil, and
/// floating 2D viewport frame inside `bounds`.
pub fn paint_minimap(
    bounds: Bounds<Pixels>,
    scene: &MinimapScene,
    palette: &Palette,
    window: &mut gpui::Window,
) {
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    if bw < MIN_RENDER_WIDTH || bh < 8.0 {
        return;
    }
    let inner_w = (bw - 2.0 * MINIMAP_INSET).max(1.0);
    let inner_h = (bh - 2.0 * MINIMAP_INSET).max(1.0);
    let origin = bounds.origin + point(px(MINIMAP_INSET), px(MINIMAP_INSET));
    let m = &scene.metrics;

    // 1. Subtle alternating lane bands so empty lanes still show vertical rhythm.
    for (lane_idx, color) in scene.lane_colors.iter().enumerate() {
        let (top, h) = m.lane_band(lane_idx, inner_h);
        if top >= inner_h || h <= 0.5 {
            continue;
        }
        let clamped_h = h.min(inner_h - top);
        if lane_idx % 2 == 1 {
            window.paint_quad(gpui::fill(
                Bounds::new(
                    origin + point(px(0.0), px(top)),
                    size(px(inner_w), px(clamped_h)),
                ),
                palette.ink(1).alpha(0.025),
            ));
        }
        // Subtle 2 px left lane color marker matching the rail below.
        let tick_h = (clamped_h * 0.68).clamp(1.5, 5.0);
        let tick_y = top + (clamped_h - tick_h) * 0.5;
        window.paint_quad(
            gpui::fill(
                Bounds::new(
                    origin + point(px(0.0), px(tick_y)),
                    size(px(2.0), px(tick_h)),
                ),
                color.alpha(0.55),
            )
            .corner_radii(px(1.0)),
        );
    }

    // 2. Pin vertical guide threads + tiny top head ticks.
    for pin in &scene.pins {
        if !pin.at.is_finite() {
            continue;
        }
        let x = m.pin_x(pin.at, inner_w);
        window.paint_quad(gpui::fill(
            Bounds::new(origin + point(px(x), px(0.0)), size(px(1.0), px(inner_h))),
            pin.color.alpha(0.35),
        ));
        window.paint_quad(gpui::fill(
            Bounds::new(
                origin + point(px((x - 0.5).clamp(0.0, (inner_w - 2.0).max(0.0))), px(0.0)),
                size(px(2.0), px(2.0)),
            ),
            pin.color.alpha(0.85),
        ));
    }

    // 3. Miniature clips in each lane's color (active open entry emphasized).
    for clip in &scene.clips {
        let r = m.clip_rect(clip.lane_idx, clip.at, clip.span, inner_w, inner_h);
        if r.w <= 0.25 || r.y >= inner_h {
            continue;
        }
        let clipped_h = r.h.min((inner_h - r.y).max(0.0));
        if clipped_h <= 0.25 {
            continue;
        }
        let fill_color = if clip.active {
            clip.color.solid()
        } else {
            clip.color.alpha(0.58)
        };
        window.paint_quad(
            gpui::fill(
                Bounds::new(
                    origin + point(px(r.x), px(r.y)),
                    size(px(r.w), px(clipped_h)),
                ),
                fill_color,
            )
            .corner_radii(px(1.0)),
        );
    }

    // 4. Soft dimming veil outside the floating viewport box (4 non-overlapping strips).
    let vp = m.viewport_rect(inner_w, inner_h);
    let veil = palette.desk.alpha(0.36);
    if vp.y > 0.5 {
        window.paint_quad(gpui::fill(
            Bounds::new(origin, size(px(inner_w), px(vp.y))),
            veil,
        ));
    }
    let below_y = vp.y + vp.h;
    if inner_h - below_y > 0.5 {
        window.paint_quad(gpui::fill(
            Bounds::new(
                origin + point(px(0.0), px(below_y)),
                size(px(inner_w), px(inner_h - below_y)),
            ),
            veil,
        ));
    }
    if vp.x > 0.5 {
        window.paint_quad(gpui::fill(
            Bounds::new(origin + point(px(0.0), px(vp.y)), size(px(vp.x), px(vp.h))),
            veil,
        ));
    }
    let right_x = vp.x + vp.w;
    if inner_w - right_x > 0.5 {
        window.paint_quad(gpui::fill(
            Bounds::new(
                origin + point(px(right_x), px(vp.y)),
                size(px(inner_w - right_x), px(vp.h)),
            ),
            veil,
        ));
    }

    // 5. Floating 2D viewport frame tracking the visible lanes window.
    let vp_bounds = Bounds::new(origin + point(px(vp.x), px(vp.y)), size(px(vp.w), px(vp.h)));
    let (frame_bg, frame_border) = if scene.dragging {
        (palette.accent.alpha(0.14), palette.accent.alpha(0.92))
    } else {
        (palette.accent.alpha(0.08), palette.accent.alpha(0.68))
    };
    window.paint_quad(gpui::quad(
        vp_bounds,
        px(3.0),
        frame_bg,
        px(1.25),
        frame_border,
        gpui::BorderStyle::Solid,
    ));
}

/// Builds [`MinimapMetrics`] from raw timeline state (pure helper so tests can
/// also verify exact world/viewport projections without duplicating formulas).
#[allow(clippy::too_many_arguments)]
pub fn compute_metrics(
    scale_min: f64,
    scale_max: f64,
    unit: f32,
    lane_h: f32,
    lane_count: usize,
    scroll_bounds_w: f32,
    scroll_max_x: f32,
    scroll_offset_x: f32,
    v_bounds_h: f32,
    v_max_y: f32,
    v_offset_y: f32,
    fallback_body_w: f32,
    fallback_body_h: f32,
    rail_w: f32,
    ruler_h: f32,
) -> MinimapMetrics {
    let viewport_w = if scroll_bounds_w > 1.0 {
        scroll_bounds_w
    } else {
        (fallback_body_w - rail_w).max(1.0)
    };
    let paper_w = model::paper_width((scale_max - scale_min) as f32 * unit, viewport_w);
    let max_scroll_x = if scroll_bounds_w > 1.0 {
        scroll_max_x.max(0.0)
    } else {
        (paper_w - viewport_w).max(0.0)
    };
    let total_w = (viewport_w + max_scroll_x).max(paper_w).max(1.0);
    let scroll_x = (-scroll_offset_x).clamp(0.0, max_scroll_x);

    let nominal_h = lane_count as f32 * lane_h + lane_h.max(model::PLUS_ROW);
    let (viewport_h, max_scroll_y) = if v_bounds_h > 1.0 {
        (v_bounds_h, v_max_y.max(0.0))
    } else {
        let vh = (fallback_body_h - ruler_h).max(lane_h).max(1.0);
        (vh, (nominal_h - vh).max(0.0))
    };
    let total_h = (viewport_h + max_scroll_y).max(nominal_h).max(1.0);
    let scroll_y = (-v_offset_y).clamp(0.0, max_scroll_y);

    MinimapMetrics {
        scale_min,
        unit,
        lane_h,
        lane_count,
        total_w,
        total_h,
        viewport_w,
        viewport_h,
        scroll_x,
        scroll_y,
        max_scroll_x,
        max_scroll_y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_frame_tracks_2d_scroll_and_inverts_accurately() {
        let metrics = MinimapMetrics {
            scale_min: 0.0,
            unit: 20.0,
            lane_h: 48.0,
            lane_count: 10,
            total_w: 3200.0,
            total_h: 528.0,
            viewport_w: 800.0,
            viewport_h: 176.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            max_scroll_x: 2400.0,
            max_scroll_y: 352.0,
        };
        let r0 = metrics.viewport_rect(320.0, 24.0);
        assert!((r0.x - 0.0).abs() < 0.01);
        assert!((r0.y - 0.0).abs() < 0.01);
        assert!((r0.w - 80.0).abs() < 0.01, "800/3200 of 320 = 80");
        assert!((r0.h - 8.0).abs() < 0.01, "176/528 of 24 = 8");

        let mid = MinimapMetrics {
            scroll_x: 1200.0,
            scroll_y: 176.0,
            ..metrics
        };
        let rm = mid.viewport_rect(320.0, 24.0);
        assert!((rm.x - 120.0).abs() < 0.01);
        assert!((rm.y - 8.0).abs() < 0.01);

        let end = MinimapMetrics {
            scroll_x: 2400.0,
            scroll_y: 352.0,
            ..metrics
        };
        let re = end.viewport_rect(320.0, 24.0);
        assert!((re.x + re.w - 320.0).abs() < 0.01);
        assert!((re.y + re.h - 24.0).abs() < 0.01);

        let (sx, sy) = metrics.scroll_for_viewport_origin(rm.x, rm.y, 320.0, 24.0);
        assert!((sx - 1200.0).abs() < 0.5);
        assert!((sy - 176.0).abs() < 0.5);
    }

    #[test]
    fn clamped_min_viewport_still_reaches_both_edges_cleanly() {
        let zoomed = MinimapMetrics {
            scale_min: 0.0,
            unit: 40.0,
            lane_h: 64.0,
            lane_count: 20,
            total_w: 40_000.0,
            total_h: 1344.0,
            viewport_w: 400.0,
            viewport_h: 120.0,
            scroll_x: 39_600.0,
            scroll_y: 1224.0,
            max_scroll_x: 39_600.0,
            max_scroll_y: 1224.0,
        };
        let r = zoomed.viewport_rect(200.0, 24.0);
        assert_eq!(r.w, MIN_VIEWPORT_W);
        assert_eq!(r.h, MIN_VIEWPORT_H);
        assert!((r.x + r.w - 200.0).abs() < 0.01);
        assert!((r.y + r.h - 24.0).abs() < 0.01);

        let (sx, sy) = zoomed.scroll_for_viewport_origin(r.x, r.y, 200.0, 24.0);
        assert!((sx - 39_600.0).abs() < 1.0);
        assert!((sy - 1224.0).abs() < 1.0);
    }

    #[test]
    fn non_scrollable_vertical_spans_full_minimap_height() {
        let short = MinimapMetrics {
            scale_min: 0.0,
            unit: 20.0,
            lane_h: 48.0,
            lane_count: 2,
            total_w: 1600.0,
            total_h: 200.0,
            viewport_w: 800.0,
            viewport_h: 200.0,
            scroll_x: 400.0,
            scroll_y: 0.0,
            max_scroll_x: 800.0,
            max_scroll_y: 0.0,
        };
        let r = short.viewport_rect(200.0, 24.0);
        assert!((r.y - 0.0).abs() < 0.01);
        assert!((r.h - 24.0).abs() < 0.01);
        assert!((r.x - 50.0).abs() < 0.01);
        assert!((r.w - 100.0).abs() < 0.01);
    }
}
