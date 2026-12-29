//! A list cell (components.md, 「侧栏 cell」; materials.css `.sand-cell`):
//! the sidebar's chapters, elements and storylines, a stats panel's jump
//! rows, a timeline lane's name.
//!
//! No hover wash. Under the pointer the cell's outline, all four sides,
//! becomes a hairline of flowing glass in the cell's colour (half its
//! colour, half the clear glass): one ring cut from one texture, so no side
//! is heavier than another. Selected, the ring goes and the brush leaves
//! beside the mark and goes round the cell once ([`SandFrame`]); when the
//! selection moves on the frame fades out whole. A cell has no press state.
//! A cell that opens nothing (`disabled`) never shows the ring. A cell
//! drawn with the frame says so to tests through the debug selector
//! `{id}-selected`.
//!
//! A cell can also lead with its own element (a disclosure and an icon, a
//! thumbnail: [`SandCell::lead`]) and carry a quieter second line under
//! its name ([`SandCell::subline`]: a material's kind or first words); with a
//! second line the row grows to fit it.
//!
//! Where the keyboard is in a list (a left-column Tab's tree, KB:
//! [`SandCell::keyboard`]) the ring stays, still: the resting selection of
//! the design system, strength 1, not flowing, under the pointer too, and
//! with the brush frame round an open row as well. It goes when the
//! keyboard leaves the list.
//!
//! Something drawn as a cell elsewhere (the compact index's name tiles,
//! r1206) takes the same ring through [`with_ring`].

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use smallvec::SmallVec;

use crate::{
    fonts::Role,
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, KindMark, SandFrame},
    style::{DrStyled, child_id},
    theme::Theme,
    tokens::{ColumnSpace, Rgb, radius},
};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How far the ring reaches inward (`--glass-rim` for a cell).
pub const RING_RIM: f32 = 3.0;

#[derive(IntoElement)]
pub struct SandCell {
    id: ElementId,
    label: SharedString,
    mark: Option<sand::Kind>,
    icon: Option<sand::Icon>,
    dense: bool,
    hollow: bool,
    color: Option<Rgb>,
    selected: bool,
    keyboard: bool,
    disabled: bool,
    font: Role,
    children: SmallVec<[AnyElement; 2]>,
    lead: Option<AnyElement>,
    sub: Option<SharedString>,
    on_click: Option<OnClick>,
    hung: bool,
    column: Option<ColumnSpace>,
    clear: f32,
}

impl SandCell {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> SandCell {
        SandCell {
            id: id.into(),
            label: label.into(),
            mark: None,
            icon: None,
            dense: false,
            hollow: false,
            color: None,
            selected: false,
            keyboard: false,
            disabled: false,
            font: Role::Ui,
            children: SmallVec::new(),
            lead: None,
            sub: None,
            on_click: None,
            hung: false,
            column: None,
            clear: 0.0,
        }
    }

    /// The kind mark before the name.
    pub fn mark(mut self, kind: sand::Kind) -> Self {
        self.mark = Some(kind);
        self
    }

    /// The mark drawn hollow (a chapter not yet begun).
    /// A brush icon where the mark goes (an action, not a thing).
    pub fn icon(mut self, icon: sand::Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The short row of a small action list (the 0.1 client's
    /// `.chapter-end-menu__item`): 22px, the index face, ink 3, the icon
    /// 14px and 6px from the words.
    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    pub fn hollow(mut self, hollow: bool) -> Self {
        self.hollow = hollow;
        self
    }

    /// The cell's colour (its storyline's or category's): the mark, the
    /// ring and the frame take it. Without one they are the clear glass
    /// and the third ink.
    pub fn color(mut self, color: Rgb) -> Self {
        self.color = Some(color);
        self
    }

    pub fn color_opt(mut self, color: Option<Rgb>) -> Self {
        self.color = color;
        self
    }

    /// Open in the editor: the brush goes round it.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The keyboard is on this row (KB): the ring stays, still, whatever
    /// the pointer does, beside the frame of an open row. A painted cell
    /// with it says so to tests through the debug selector `{id}-keyboard`.
    pub fn keyboard(mut self, keyboard: bool) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// Opens nothing (a lane with no entity): no ring, no click.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The name's face: places (chapters, storylines) are in the structure
    /// face; things in the interface face.
    pub fn font(mut self, role: Role) -> Self {
        self.font = role;
        self
    }

    /// Called on every click; `ClickEvent::click_count` tells a double
    /// click (keep a preview) from a single one.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// An element before everything else in the row (before the mark).
    pub fn lead(mut self, lead: impl IntoElement) -> Self {
        self.lead = Some(lead.into_any_element());
        self
    }

    /// A second line under the name, in the index face, quieter.
    pub fn subline(mut self, sub: impl Into<SharedString>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    /// The entry is attached here rather than living here: the mark under
    /// its name ([`crate::sand::hung_mark`], r1206).
    pub fn hung(mut self, hung: bool) -> Self {
        self.hung = hung;
        self
    }

    /// A row of the left column: as tall and as padded as the column's
    /// density has it (界面紧凑度, r1206). Elsewhere a cell keeps the
    /// standard room.
    pub fn column(mut self, space: ColumnSpace) -> Self {
        self.column = Some(space);
        self
    }

    /// Something stands just before the cell (a fold's arrow): the cell,
    /// its ring and its frame begin `clear` further in, so the frame's
    /// side does not cross it, and what the cell holds stays where it was
    /// (r1206).
    pub fn clear_left(mut self, clear: f32) -> Self {
        self.clear = clear.max(0.0);
        self
    }
}

/// Things after the name (a count, a trailing mark), in the row.
impl ParentElement for SandCell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// The ring's colour: half the cell's colour, half the clear glass
/// (`--cell-line`).
pub fn ring_tone(color: Option<Rgb>, glass_clear: Rgb) -> Tone {
    color.map_or(Tone::Clear, |c| Tone::Color(c.mix(glass_clear, 0.5)))
}

/// A cell's ring on `el` (its first child, under the rest), and the hover
/// that lights it: hidden glass in half the cell's colour that answers the
/// pointer, never while `selected` (the frame shows it then) nor while the
/// list scrolls; where the `keyboard` is, held still. A cell that opens
/// nothing (`interactive` false) never shows it. [`SandCell`] draws its
/// own with it, and so does what is drawn as a cell elsewhere (the compact
/// index's name tiles, r1206: 「紧凑索引砂笔框里面的cell没有hover效果」).
#[allow(clippy::too_many_arguments)]
pub fn with_ring(
    el: Stateful<Div>,
    id: &ElementId,
    color: Option<Rgb>,
    selected: bool,
    keyboard: bool,
    interactive: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let keyboard = keyboard && interactive;
    let ring = glass::use_state(
        child_id(id, "ring"),
        Kind::Hidden,
        Mode::default(),
        keyboard,
        theme,
        window,
        cx,
    );
    let pointer = window.use_keyed_state(child_id(id, "pointer"), cx, |_, _| false);
    if cx.has_active_drag() {
        // The row being dragged is not pointed at any more either, and its
        // last move before the drag said it was.
        pointer.update(cx, |p, _| *p = false);
    }
    let over = *pointer.read(cx) && interactive && !selected;
    ring.update(cx, |r, _| {
        r.set_hover(over);
        r.set_pressed(false);
    });
    let spec = Spec::new(ring_tone(color, p.glass_clear), radius::SM).rim(RING_RIM);
    let show_ring = {
        let now = crate::anim::now();
        let r = ring.read(cx);
        keyboard || over || r.moving(now) || spec.look(r, now, p).opacity > 0.003
    };
    let ring_hover = ring.clone();
    let ring_move = ring.clone();
    let pointer_move = pointer.clone();
    let name = id.clone();
    el.when(show_ring, |el| {
        el.child(
            div()
                .debug_selector(move || format!("{name}-ring"))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(glass::layer(ring, spec, theme)),
        )
    })
    .on_hover(move |hovered, _, cx| {
        if *hovered && crate::scroll_activity::is_scrolling(cx) {
            return;
        }
        if *pointer.read(cx) != *hovered {
            pointer.update(cx, |p, _| *p = *hovered);
        }
        let show = *hovered && interactive && !selected;
        if ring_hover.read(cx).hover != show {
            ring_hover.update(cx, |r, cx| {
                if r.set_hover(show) {
                    cx.notify();
                }
            });
        }
    })
    .on_mouse_move(move |_, _, cx| {
        // A thing carried over the row lands there or does not (its
        // drop's own wash): the row is not pointed at. And nothing would
        // say the pointer left it, so its ring would stay.
        if cx.has_active_drag() {
            return;
        }
        if !*pointer_move.read(cx) && !crate::scroll_activity::is_scrolling(cx) {
            pointer_move.update(cx, |p, _| *p = true);
            let show = interactive && !selected;
            if ring_move.read(cx).hover != show {
                ring_move.update(cx, |r, cx| {
                    if r.set_hover(show) {
                        cx.notify();
                    }
                });
            }
        }
    })
}

impl RenderOnce for SandCell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let selected = self.selected;
        let interactive = !self.disabled;
        let keyboard = self.keyboard && interactive;
        let mark = self.mark.map(|kind| {
            let m = KindMark::new(child_id(&self.id, "mark"), kind).hollow(self.hollow);
            match self.color {
                Some(c) => m.color(c),
                None => m,
            }
        });
        let frame = SandFrame::new(child_id(&self.id, "frame"), selected && interactive);
        let frame = match self.color {
            Some(c) => frame.color(c),
            None => frame,
        };
        let dense = self.dense;
        let ink = if selected {
            p.ink(1)
        } else if dense {
            p.ink(3)
        } else {
            p.ink(2)
        };
        let icon = self
            .icon
            .map(|i| sand::icon(i, if dense { 14.0 } else { 16.0 }, ink.solid()));
        let two_lines = self.sub.is_some();
        let selected_selector = self.id.clone();
        let label = div()
            // A dense row sizes to its words (a column of actions as wide
            // as its longest); a list row fills its width and truncates with
            // an ellipsis rather than hard-clipping mid-character.
            .when(!dense, |el| el.flex_1().min_w_0().truncate())
            .when(dense, |el| el.whitespace_nowrap())
            // The brush frame says so to tests (`{id}-selected`).
            .when(selected && interactive, |el| {
                el.debug_selector(move || format!("{selected_selector}-selected"))
            })
            .child(self.label.clone());
        // An attached entry: the mark under its name, beside the clipped
        // name in a box that does not clip.
        let label =
            if self.hung && !dense {
                let tag = self.id.clone();
                div().relative().flex_1().min_w_0().child(label).child(
                    sand::hung_mark(window, cx).debug_selector(move || format!("{tag}-hung")),
                )
            } else {
                label
            };
        let label = match self.sub {
            None => label.into_any_element(),
            Some(sub) => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(label)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(sub),
                )
                .into_any_element(),
        };
        let keyboard_selector = self.id.clone();
        // The left column's room (界面紧凑度), else the standard.
        let room = self.column.unwrap_or(ColumnSpace::STANDARD);
        let row = room.row(&s);
        let (pad, gap) = if dense {
            (8.0, 6.0)
        } else {
            (room.cell_pad, room.cell_gap)
        };
        let cell = div()
            .id(self.id.clone())
            .when(keyboard, |el| {
                el.debug_selector(move || format!("{keyboard_selector}-keyboard"))
            })
            .relative()
            .when(!two_lines, |el| el.h(px(if dense { 22.0 } else { row })))
            .when(two_lines, |el| el.min_h(px(row)).py(px(5.0)))
            // What the cell holds begins a gap further in than its padding
            // (where it stood while the frame at rest took a place among
            // its children; the frame takes none now, r1206).
            .ml(px(self.clear))
            .pl(px(pad + gap - self.clear))
            .pr(px(pad))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap))
            .rounded(px(radius::SM))
            .font_role(if dense { Role::Index } else { self.font })
            .type_px(s.secondary, if dense { 18.0 } else { s.line_body })
            .text_color(ink.solid());
        let id = self.id.clone();
        with_ring(
            cell,
            &id,
            self.color,
            selected,
            keyboard,
            interactive,
            window,
            cx,
        )
        .child(frame)
        .children(self.lead)
        .children(mark)
        .children(icon)
        .child(label)
        .children(self.children)
        .role(gpui::Role::ListItem)
        .aria_label(self.label)
        .aria_selected(selected)
        .when(interactive && self.on_click.is_some(), |el| {
            el.cursor_pointer()
        })
        .when_some(self.on_click.filter(|_| interactive), |el, f| {
            el.on_click(move |e, w, cx| f(e, w, cx))
        })
    }
}
