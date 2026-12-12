//! A [`Plan`] as GPUI elements, every style step on a dr-ui token (§4
//! 「风格甲」): the three faces are the App's roles (serif the manuscript's,
//! sans the interface's, mono the index's), the four sizes the interface
//! scale, the four inks the palette's, the edges a hairline, a resting glass
//! rim or a resting sand frame, the grounds the paper or a wash of ink, the
//! arc and the marks dr-ui's sand. Nothing here has a colour of its own:
//! light and dark come from the theme.
//!
//! A host that edits values ([`Edit`]) is handed each value node and each
//! list item as it is drawn, and puts its own controls there.

use std::rc::Rc;
use std::sync::Arc;

use dr_model::custom_module::{
    Align, Background, BlockKind, Border, BoxDir, Column, Connector, Decoration, EachDir, Font,
    Separator, TextSize, Width,
};
use dr_ui::{
    Theme,
    components::{paper, traces},
    fonts::Role,
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    sand::{self, Icon, KindMark, SandFrame, SandMask},
    style::{DrStyled, child_id},
    text::wrapped,
    tokens::{Rgb, surface},
};
use gpui::{
    AnyElement, App, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton, ObjectFit,
    ParentElement, RenderImage, SharedString, Styled, StyledImage as _, Window, canvas, div, img,
    point, prelude::FluentBuilder as _, px, relative, size, svg,
};

use crate::Picture;
use crate::plan::{
    Content, Fill, NodePath, PBox, PEach, PItem, PNode, PText, PValue, Plan, TextStyle,
};

/// What the workbench's preview adds (CM3, `custom-modules.md` §8): a press
/// on a node of the look picks it (the innermost under the pointer), the
/// picked one is ringed, the others ringed faintly under the pointer.
#[derive(Clone)]
pub struct Picking {
    pub picked: Option<NodePath>,
    pub on_pick: OnPick,
}

/// What a press on a node of the preview does with its path.
pub type OnPick = Rc<dyn Fn(&[u16], &mut Window, &mut App)>;

/// How a value with nothing kept is drawn read-only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blanks {
    /// A dash in the faintest ink.
    #[default]
    Dash,
    /// The block's name in the faintest ink (the workbench's 「空」).
    Names,
}

/// A host that edits the values it draws (the entry page).
pub trait Edit {
    /// What stands where a value node is: `display` is the value as it is
    /// drawn read-only, in the node's type.
    fn value(
        &self,
        value: &PValue,
        id: ElementId,
        display: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;

    /// One item of a list (`body` is the item as drawn).
    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        each: &PEach,
        index: usize,
        item: &PItem,
        id: ElementId,
        body: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;

    /// What follows a list's items (its 「加一项」), if anything.
    fn after_items(
        &self,
        each: &PEach,
        id: ElementId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement>;
}

/// The resting strength of a box's 「砂笔框」 edge (a region comment's).
pub const SAND_REST: f32 = 0.5;
/// A dot of a number shown as dots, and the gap after it.
pub const DOT: f32 = 10.0;
pub const DOT_GAP: f32 = 3.0;
/// A select shown as a mark.
pub const MARK: f32 = 13.0;
/// An image value's height.
pub const IMAGE_HEIGHT: f32 = 64.0;
/// An empty image value's brushed mount, its strength (r1204).
pub const MOUNT_STRENGTH: f32 = 0.55;
/// Between two entries of an entry value, and the strength of the dry
/// stroke under each title (r1204).
pub const ENTRY_GAP: f32 = 18.0;
pub const ENTRY_STROKE: f32 = 0.7;
/// A list's axis: the room it takes, where its line runs, its dots.
const AXIS_ROOM: f32 = 14.0;
const AXIS_LINE: f32 = 4.0;
const AXIS_DOT: f32 = 7.0;

/// Paints `plan`. `id` names the look (element ids under it are made from
/// it); `edit`, when given, puts the host's controls in the value nodes.
pub fn paint(
    id: impl Into<ElementId>,
    plan: &Plan,
    blanks: Blanks,
    edit: Option<&dyn Edit>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    paint_with(id, plan, blanks, edit, theme, None, window, cx)
}

/// [`paint`] in `theme` (the workbench's preview shows the dark look in a
/// light window and back) and, with `picking`, nodes that can be picked.
#[allow(clippy::too_many_arguments)]
pub fn paint_with(
    id: impl Into<ElementId>,
    plan: &Plan,
    blanks: Blanks,
    edit: Option<&dyn Edit>,
    theme: Theme,
    picking: Option<Picking>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let mut p = Painter {
        blanks,
        edit,
        theme,
        picking,
        card: None,
    };
    p.node(&plan.root, child_id(&id, "root"), false, window, cx)
}

/// What a card's picture is as wide as its cell at: its proportions,
/// width over height (`None`: square).
pub type Ratio<'e> = &'e dyn Fn(&Picture) -> Option<f32>;

/// A look on a board card (r1205 B2, [`crate::card`]): `plan` as
/// [`crate::card::card_plan`] left it, read-only, in `theme` (the card's,
/// [`crate::card::card_theme`]); a picture as wide as its cell at its own
/// proportions, which `ratio` gives.
pub fn paint_card(
    id: impl Into<ElementId>,
    plan: &Plan,
    theme: Theme,
    ratio: Ratio<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let mut p = Painter {
        blanks: Blanks::Dash,
        edit: None,
        theme,
        picking: None,
        card: Some(ratio),
    };
    p.node(&plan.root, child_id(&id, "root"), false, window, cx)
}

struct Painter<'e> {
    blanks: Blanks,
    edit: Option<&'e dyn Edit>,
    theme: Theme,
    picking: Option<Picking>,
    /// On a board card: a picture's proportions.
    card: Option<Ratio<'e>>,
}

/// The interface role a face is drawn with.
pub fn role(font: Font) -> Role {
    match font {
        Font::Serif => Role::Prose,
        Font::Sans => Role::Ui,
        Font::Mono => Role::Code,
    }
}

/// A size's font size and line height on the interface scale, px.
pub fn type_px(size: TextSize, theme: &Theme) -> (f32, f32) {
    let s = theme.scale;
    match size {
        TextSize::Title => (s.heading, (s.heading * 1.4).round()),
        TextSize::Body => (s.body, s.line_body),
        TextSize::Small => (s.secondary, (s.secondary * 1.4).round()),
        TextSize::Note => (s.caption, s.line_caption),
    }
}

/// An ink step (1 darkest to 4 faintest) on the palette.
pub fn ink(level: u8, theme: &Theme) -> Rgb {
    theme.palette.ink(usize::from(level.clamp(1, 4)))
}

/// `el` in a value's or text's type: its face, size and ink.
pub fn typed<E: Styled>(el: E, style: TextStyle, theme: &Theme) -> E {
    let (size, line) = type_px(style.size, theme);
    el.font_role(role(style.font))
        .type_px(size, line)
        .text_color(ink(style.ink, theme).solid())
}

/// How a node takes the width its parent gives it.
fn sized<E: Styled>(el: E, width: Width, in_row: bool) -> E {
    match (width, in_row) {
        (Width::Fill, true) => el.flex_1().min_w_0(),
        (Width::Fill, false) => el.w_full(),
        (Width::Hug, true) => el.flex_none(),
        (Width::Hug, false) => el.self_start(),
        (Width::Auto, _) => el,
    }
}

fn aligned<E: Styled>(el: E, align: Align) -> E {
    match align {
        Align::Start => el.items_start(),
        Align::Center => el.items_center(),
        Align::End => el.items_end(),
        Align::Stretch => el.items_stretch(),
    }
}

impl Painter<'_> {
    fn sand(&self, color: Rgb) -> Hsla {
        let p = self.theme.palette;
        p.sand_on(color, p.page).solid()
    }

    fn node(
        &mut self,
        n: &PNode,
        id: ElementId,
        in_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match n {
            PNode::Box(b) => self.boxed(b, id, in_row, window, cx),
            PNode::Each(e) => self.each(e, id, in_row, window, cx),
            PNode::Value(v) => self.value(v, id, in_row, window, cx),
            PNode::Text(t) => self.text(t, id, in_row),
            PNode::Mark(m) => self.mark(&m.mark, &m.node, id),
        }
    }

    fn boxed(
        &mut self,
        b: &PBox,
        id: ElementId,
        in_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = self.theme.palette;
        let paper_glass = b.bg == Background::Paper && b.border == Border::Glass;
        let el = if b.border == Border::Glass {
            let mut spec = Spec::new(Tone::Clear, b.radius);
            if b.bg == Background::Paper {
                spec = spec.filled(p.page);
            }
            glass::glass_box(
                id.clone(),
                GlassKind::Still,
                Mode::default(),
                false,
                spec,
                window,
                cx,
            )
        } else {
            div().id(id.clone())
        };
        let mut el = sized(el.relative().flex().min_w_0(), b.width, in_row)
            .gap(px(b.gap))
            .p(px(b.pad))
            .rounded(px(b.radius))
            .when_some(b.max, |el, max| el.max_w(px(max)));
        el = match b.bg {
            Background::None => el,
            Background::Paper if !paper_glass => el,
            Background::Paper => el.bg(p.page.solid()),
            Background::Wash => el.bg(p.wash_subtle()),
        };
        if b.border == Border::Hair {
            el = el.border(px(surface::HAIRLINE)).border_color(p.hairline());
        }
        let kids_in_row = b.dir == BoxDir::Row;
        el = match b.dir {
            BoxDir::Col => aligned(el.flex_col(), b.align),
            BoxDir::Row => aligned(el.flex_row(), b.align).when(!b.nowrap, |el| el.flex_wrap()),
            BoxDir::Grid => el.flex_col(),
        };
        if b.dir == BoxDir::Grid {
            let cols = if b.cols.is_empty() {
                vec![Column::Fill(dr_model::custom_module::ColumnFill::Fill)]
            } else {
                b.cols.clone()
            };
            for (r, row) in b.kids.chunks(cols.len()).enumerate() {
                let mut line = aligned(div().flex().flex_row().min_w_0().gap(px(b.gap)), b.align);
                for (c, kid) in row.iter().enumerate() {
                    let cell = match cols[c] {
                        Column::Fixed(w) => div().w(px(f32::from(w))).flex_none(),
                        Column::Fill(_) => div().flex_1().min_w_0(),
                    };
                    let kid_id = child_id(&id, format!("{}", r * cols.len() + c));
                    let kid = self.node(kid, kid_id, false, window, cx);
                    let kid = if paper_glass {
                        glass::surface(Ground::flat(p.page), kid).into_any_element()
                    } else {
                        kid
                    };
                    line = line.child(cell.flex().flex_col().child(kid));
                }
                el = el.child(line);
            }
        } else {
            for (i, kid) in b.kids.iter().enumerate() {
                let kid = self.node(kid, child_id(&id, format!("{i}")), kids_in_row, window, cx);
                let kid = if paper_glass {
                    glass::surface(Ground::flat(p.page), kid).into_any_element()
                } else {
                    kid
                };
                el = el.child(kid);
            }
        }
        if b.border == Border::Sand {
            el = el.child(
                SandFrame::new(child_id(&id, "frame"), false)
                    .rest(SAND_REST)
                    .color(p.ink(3)),
            );
        }
        if b.deco == Decoration::Arc {
            el = el.child(arc(child_id(&id, "arc"), self.sand(p.ink(3))));
        }
        let out = self.pickable(el, &b.node, &id);
        if b.bg == Background::Paper && !paper_glass {
            paper::flat_surface(p.page, out).into_any_element()
        } else {
            out.into_any_element()
        }
    }

    fn each(
        &mut self,
        e: &PEach,
        id: ElementId,
        in_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = self.theme.palette;
        let row = e.dir == EachDir::Row;
        let mut el = div()
            .id(id.clone())
            .relative()
            .flex()
            .min_w_0()
            .gap(px(e.gap));
        el = if row {
            el.flex_row().flex_wrap().items_center()
        } else {
            el.flex_col()
        };
        if !in_row {
            el = el.w_full();
        }
        let axis = e.sep == Separator::Axis && !e.items.is_empty();
        if axis {
            let line = div().absolute().bg(p.hairline());
            el = if row {
                el.pt(px(AXIS_ROOM)).child(
                    line.left_0()
                        .right_0()
                        .top(px(AXIS_LINE))
                        .h(px(surface::HAIRLINE * 2.0)),
                )
            } else {
                el.pl(px(AXIS_ROOM)).child(
                    line.top(px(AXIS_ROOM / 2.0))
                        .bottom(px(AXIS_ROOM / 2.0))
                        .left(px(AXIS_LINE))
                        .w(px(surface::HAIRLINE * 2.0)),
                )
            };
        }
        let dot = self.sand(p.ink(3));
        for (i, item) in e.items.iter().enumerate() {
            if i > 0 && e.link == Connector::Arrow {
                el = el.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(sand::icon(
                            if row {
                                Icon::ArrowForward
                            } else {
                                Icon::ArrowDown
                            },
                            12.0,
                            p.ink(4).solid(),
                        )),
                );
            }
            let item_id = child_id(
                &id,
                match &item.id {
                    Some(item) => format!("item-{item}"),
                    None => format!("item#{i}"),
                },
            );
            let body = self.boxed(&item.body, child_id(&item_id, "body"), row, window, cx);
            let mut wrap = div().relative().flex().min_w_0().child(body);
            wrap = if row {
                wrap.flex_row()
            } else {
                wrap.flex_col()
            };
            if i > 0 && e.sep == Separator::Hair {
                wrap = if row {
                    wrap.border_l(px(surface::HAIRLINE))
                } else {
                    wrap.border_t(px(surface::HAIRLINE))
                }
                .border_color(p.hairline());
            }
            if axis {
                let mark = svg()
                    .path(SandMask::Blob0.shared_path())
                    .size(px(AXIS_DOT))
                    .text_color(dot)
                    .absolute();
                wrap = wrap.child(if row {
                    mark.top(px(-(AXIS_ROOM - AXIS_LINE) + 1.0)).left(px(2.0))
                } else {
                    mark.left(px(-(AXIS_ROOM - 1.0)))
                        .top(relative(0.5))
                        .mt(px(-AXIS_DOT / 2.0))
                });
            }
            let wrap = wrap.into_any_element();
            let drawn = match self.edit {
                Some(edit) => edit.item(e, i, item, item_id, wrap, window, cx),
                None => wrap,
            };
            el = el.child(drawn);
        }
        if let Some(edit) = self.edit
            && let Some(after) = edit.after_items(e, child_id(&id, "after"), window, cx)
        {
            el = el.child(after);
        }
        self.pickable(el, &e.node, &id).into_any_element()
    }

    fn text(&self, t: &PText, id: ElementId, in_row: bool) -> AnyElement {
        let el = sized(
            typed(div().id(id.clone()).min_w_0(), t.style, &self.theme),
            t.width,
            in_row,
        )
        .child(wrapped(t.text.clone()));
        self.pickable(el, &t.node, &id).into_any_element()
    }

    fn mark(&self, name: &str, node: &NodePath, id: ElementId) -> AnyElement {
        let el = div()
            .id(child_id(&id, "at"))
            .flex_none()
            .flex()
            .items_center()
            .child(KindMark::new(id.clone(), mark_kind(name)).color(self.theme.palette.ink(2)));
        self.pickable(el, node, &id).into_any_element()
    }

    /// `el` (node `node`) as the preview's picking makes it: pressed, it is
    /// picked; ringed when it is the picked one, faintly under the pointer.
    fn pickable(
        &self,
        el: gpui::Stateful<gpui::Div>,
        node: &NodePath,
        id: &ElementId,
    ) -> gpui::Stateful<gpui::Div> {
        let Some(picking) = &self.picking else {
            return el;
        };
        let accent = self.theme.palette.accent;
        let picked = picking.picked.as_deref() == Some(node.as_slice());
        let group = SharedString::from(format!("pick:{id}"));
        let ring = div()
            .absolute()
            .top(px(-PICK_RING))
            .left(px(-PICK_RING))
            .right(px(-PICK_RING))
            .bottom(px(-PICK_RING))
            .rounded(px(2.0))
            .border(px(1.0))
            .border_color(if picked {
                accent.solid()
            } else {
                accent.alpha(0.0)
            })
            .when(!picked, |r| {
                r.group_hover(group.clone(), move |st| st.border_color(accent.alpha(0.55)))
            });
        let on_pick = picking.on_pick.clone();
        let path = node.clone();
        el.relative()
            .group(group)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_pick(&path, window, cx);
            })
            .child(ring)
    }

    fn value(
        &mut self,
        v: &PValue,
        id: ElementId,
        in_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let display = match (&v.content, self.card) {
            (
                Content::Image(
                    picture @ Picture {
                        path: Some(path), ..
                    },
                ),
                Some(ratio),
            ) => crate::card::picture(path.clone(), ratio(picture).unwrap_or(1.0), &self.theme)
                .into_any_element(),
            _ => display(v, self.blanks, &self.theme),
        };
        let el = sized(div().id(id.clone()).min_w_0(), v.width, in_row);
        match self.edit {
            Some(edit) => el
                .child(edit.value(v, child_id(&id, "edit"), display, window, cx))
                .into_any_element(),
            None => self
                .pickable(el.child(display), &v.node, &id)
                .into_any_element(),
        }
    }
}

/// `v` as it is drawn read-only, in its node's type.
pub fn display(v: &PValue, blanks: Blanks, theme: &Theme) -> AnyElement {
    let p = theme.palette;
    let sand = |c: Rgb| p.sand_on(c, p.page).solid();
    let text = |s: String| {
        let w = wrapped(s);
        match v.lines {
            Some(n) => w.max_lines(usize::from(n)),
            None => w,
        }
    };
    let typed_div = || typed(div().min_w_0(), v.style, theme);
    let with_suffix = |el: gpui::Div| match &v.suffix {
        Some(s) => el.child(s.clone()),
        None => el,
    };
    match &v.content {
        Content::Words(s) => {
            let words = match &v.suffix {
                Some(suffix) => format!("{s}{suffix}"),
                None => s.clone(),
            };
            typed_div().child(text(words)).into_any_element()
        }
        Content::Count(n) => {
            with_suffix(typed_div().flex().flex_row().child(format!("{n}"))).into_any_element()
        }
        Content::Missing => {
            let words = match blanks {
                Blanks::Dash => "—".to_owned(),
                Blanks::Names => v.name.clone(),
            };
            typed_div()
                .text_color(p.ink(4).solid())
                .child(text(words))
                .into_any_element()
        }
        // A toggle is a seal (r1204, 「砂笔」): hollow and faint off, stamped
        // solid on; its name after it.
        Content::Toggle(on) => {
            let (_, line) = type_px(v.style.size, theme);
            let seal = (line - 4.0).clamp(12.0, traces::SEAL_SIZE);
            let (mask, strength) = if *on {
                (SandMask::MarkSquare, traces::SEAL_ON)
            } else {
                (SandMask::MarkSquareHollow, traces::SEAL_OFF)
            };
            typed_div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px((seal * 0.45).round()))
                .child(
                    svg()
                        .path(mask.shared_path())
                        .size(px(seal))
                        .flex_none()
                        .text_color(p.sand_on(p.ink(2), p.page).alpha(strength)),
                )
                .child(v.name.clone())
                .into_any_element()
        }
        Content::Choices(xs) => typed_div().child(text(xs.join(" · "))).into_any_element(),
        // Each entry's title with a dry stroke under it (r1204).
        Content::Entries(xs) => typed_div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(px(ENTRY_GAP))
            .gap_y(px(4.0))
            .children(xs.iter().map(|e| {
                div().relative().child(e.title.clone()).child(
                    div()
                        .absolute()
                        .left_0()
                        .right(px(-2.0))
                        .bottom_0()
                        .h(px(4.0))
                        .child(
                            svg()
                                .path(SandMask::Ul.shared_path())
                                .size_full()
                                .text_color(p.sand_on(p.ink(3), p.page).alpha(ENTRY_STROKE)),
                        ),
                )
            }))
            .into_any_element(),
        Content::Dots { filled, of } => {
            let color = sand(ink(v.style.ink, theme));
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(DOT_GAP))
                .py(px(2.0))
                .children((0..*of).map(|i| {
                    let mask = dot_mask(i, i < *filled);
                    svg()
                        .path(mask.shared_path())
                        .size(px(DOT))
                        .flex_none()
                        .text_color(color)
                }))
                .into_any_element()
        }
        Content::Mark(fill) => mark_of(*fill, sand(ink(v.style.ink, theme)))
            .py(px(2.0))
            .into_any_element(),
        Content::Image(picture) => {
            let frame = div()
                .w_full()
                .h(px(IMAGE_HEIGHT))
                .rounded(px(2.0))
                .overflow_hidden();
            match &picture.path {
                Some(path) => frame
                    .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
                    .into_any_element(),
                // No picture: a brushed mount round the picture icon (r1204).
                None => frame
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(SandMask::FrameBox.shared_path())
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .text_color(p.sand_on(p.ink(3), p.page).alpha(MOUNT_STRENGTH)),
                    )
                    .child(sand::icon(Icon::Image, 16.0, p.ink(4).solid()))
                    .into_any_element(),
            }
        }
    }
}

/// A select's mark (§4): a hollow ring, half filled, or full.
pub fn mark_of(fill: Fill, color: Hsla) -> gpui::Div {
    let ring = svg()
        .path(SandMask::Blob0Hollow.shared_path())
        .size(px(MARK))
        .absolute()
        .top_0()
        .left_0()
        .text_color(color);
    let full = svg()
        .path(SandMask::Blob0.shared_path())
        .size(px(MARK))
        .text_color(color);
    let slot = div().relative().flex_none().size(px(MARK));
    match fill {
        Fill::Hollow => slot.child(ring),
        Fill::Half => slot.child(ring).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h(px(MARK))
                .w(px(MARK / 2.0))
                .overflow_hidden()
                .child(full),
        ),
        Fill::Full => slot.child(full.absolute().top_0().left_0()),
    }
}

fn dot_mask(i: u8, filled: bool) -> SandMask {
    use SandMask as M;
    let i = usize::from(i) % 6;
    if filled {
        [M::Blob0, M::Blob1, M::Blob2, M::Blob3, M::Blob4, M::Blob5][i]
    } else {
        [
            M::Blob0Hollow,
            M::Blob1Hollow,
            M::Blob2Hollow,
            M::Blob3Hollow,
            M::Blob4Hollow,
            M::Blob5Hollow,
        ][i]
    }
}

/// A mark node's sand mark, by the names the mark pickers list
/// (`dr_shell::book::v3::mark`, the same seven).
pub fn mark_kind(name: &str) -> sand::Kind {
    match name {
        "book" => sand::Kind::All,
        "file-text" => sand::Kind::Chapter(0),
        "lightbulb" => sand::Kind::Drift { loose: false },
        "folder" => sand::Kind::Category,
        "compass" => sand::Kind::Storyline,
        "git-branch" => sand::Kind::DriftGroup,
        _ => sand::Kind::Element,
    }
}

/// Whether a value of `kind` is drawn with words (and so is typed into in
/// place).
pub fn is_wordy(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Text | BlockKind::LongText | BlockKind::Number | BlockKind::Date
    )
}

/// The arc decoration (§4 「弧线」): one dry stroke over the box, the
/// prototype's `M1 19 Q50 -8 99 19` stretched across its width.
fn arc(id: ElementId, color: Hsla) -> impl IntoElement {
    div()
        .absolute()
        .top(px(-14.0))
        .left(relative(0.06))
        .w(relative(0.88))
        .h(px(22.0))
        .child(ArcStroke { id, color })
}

#[derive(IntoElement)]
struct ArcStroke {
    id: ElementId,
    color: Hsla,
}

/// The arc's stroke as an image, where it lies from the box's corner and how
/// big it is, px.
type ArcImage = (Arc<RenderImage>, (f32, f32), (f32, f32));

#[derive(Default)]
struct ArcCache {
    key: Option<(u32, u32, u32, [u8; 4])>,
    image: Option<ArcImage>,
}

impl gpui::RenderOnce for ArcStroke {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cache = window.use_keyed_state(self.id.clone(), cx, |_, _| ArcCache::default());
        let color = self.color;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let scale = window.scale_factor();
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let rgba = color.to_rgb();
                let rgb = [
                    (rgba.r * 255.0) as u8,
                    (rgba.g * 255.0) as u8,
                    (rgba.b * 255.0) as u8,
                    (rgba.a * 255.0) as u8,
                ];
                let key = (w as u32, h as u32, (scale * 100.0) as u32, rgb);
                cache.update(cx, |c, _| {
                    if c.key != Some(key) {
                        if let Some((old, _, _)) = c.image.take() {
                            let _ = window.drop_image(old);
                        }
                        c.key = Some(key);
                        let pts = sand::line::quadratic(
                            (1.0, h - 3.0),
                            (w / 2.0, -8.0),
                            (w - 1.0, h - 3.0),
                        );
                        if let Some(line) = sand::line::along(&pts, 3.0, scale, 7) {
                            let image = line.image([rgb[0], rgb[1], rgb[2]], rgba.a);
                            c.image = Some((
                                image,
                                line.origin,
                                (
                                    line.stroke.width as f32 / scale,
                                    line.stroke.height as f32 / scale,
                                ),
                            ));
                        }
                    }
                    if let Some((image, origin, sz)) = &c.image {
                        let at = gpui::Bounds::new(
                            point(
                                bounds.origin.x + px(origin.0),
                                bounds.origin.y + px(origin.1),
                            ),
                            size(px(sz.0), px(sz.1)),
                        );
                        let _ = window.paint_image(
                            at,
                            at,
                            gpui::Corners::default(),
                            image.clone(),
                            0,
                            false,
                        );
                    }
                });
            },
        )
        .size_full()
    }
}

/// How far outside a node the picked node's ring is drawn, px.
const PICK_RING: f32 = 2.0;

/// Element ids made from a look's id and a list's or value's place, so
/// controls keep their state across refreshes.
pub fn value_id(look: &ElementId, v: &PValue) -> ElementId {
    let path: Vec<String> = v
        .path
        .iter()
        .map(|s| format!("{}:{}", s.list, s.item))
        .collect();
    child_id(look, format!("{}/{}", path.join("/"), v.block))
}
