//! An island's cards painted as one layer of the scene (r1206 P2).
//!
//! GPUI gives every quad and sprite painted outside a layer its place in the
//! drawing order by searching what was painted before for the highest thing
//! under it. On a heavy book's islands that search, once for each card's
//! frame, was a third of a frame's painting. Inside a layer, everything
//! takes the layer's place, found once.
//!
//! What changes is only the order of things that do not overlap: the cards
//! never overlap one another, and inside a card its frame comes before its
//! mark and its name, as before (GPUI draws a layer's quads before its
//! sprites, and a name's line is a layer of its own above). What overlaps
//! the cards from outside (the island's box and name, a group's heading at
//! the least zoom) was painted before them and stays under them: the layer
//! is placed above all of it, as each card's frame was.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Window,
};

/// Paints `child` as one layer: laid out and prepainted as it would be
/// alone.
pub(super) struct Layer(pub AnyElement);

impl Element for Layer {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.paint_layer(bounds, |window| self.0.paint(window, cx));
    }
}
