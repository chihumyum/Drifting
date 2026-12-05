//! The islands canvas for a filled left Tab (`群岛`).
//!
//! Balanced skyline islands for the Tab's levels (separating resident
//! entries and accepted memberships), three zoom LODs, the relations and
//! the shared-paragraph lines (`Workspace::entry_cooccurrences`) between
//! cards, and drag-drop reassignment through
//! `dr_view_elements::data::v3::{drop_target, prepare_drop}`.
//!
//! Clicking an element opens the shared detail card (`dr_view_peek`), which
//! grows into a sheet holding the real canonical v3
//! `dr_shell::v3::page::EntryPage`. 2026-12-06 作者定：左栏铺满的「关系」删掉
//! (「现在island里面的表达就够了」): the relation canvas, its stored positions
//! (`Entry.layout.relation_graph`) and its remembered layout are gone.

pub mod isles;
pub mod memory;
pub mod view;

use dr_shell::v3::Rendered;
use futures::FutureExt as _;
use gpui::{
    App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement, Render, Styled,
    WeakEntity, Window, div,
};

pub use dr_view_peek::{PeekMode, SheetResizeDrag};
pub use isles::{
    CELL_H, CELL_W, ElementCenter, ExtractedIslands, IslandGroupLayout, IslandItem, IslandModel,
    IslePair, IslesLod, LayoutBounds, LayoutInput, LayoutPlacement, LayoutResult, LayoutSide,
    PinnedGrid, UNCATEGORIZED_KEY, WorldPoint, extract_v3_islands, isle_companions,
    isle_mark_weight, isle_neighbours, isle_pairs, isles_lod, major_element_ids,
    solve_super_element_layout,
};
pub use memory::{MEMORY_KEY, OverviewMemory, parse_overview_memory, serialize_overview_memory};
pub use view::{ElementCarryDrag, ElementOverview, IslandSubject, OverviewHeadEnd, RelationCurve};

#[derive(Default)]
pub(crate) struct Registry {
    pub(crate) frozen: bool,
    pub(crate) views: Vec<WeakEntity<ElementOverview>>,
}

impl Global for Registry {}

pub(crate) fn is_frozen(cx: &App) -> bool {
    cx.try_global::<Registry>().is_some_and(|r| r.frozen) || dr_shell::release::is_releasing(cx)
}

/// Registers the islands canvas and its library-release barriers.
pub fn init(cx: &mut App) {
    if !cx.has_global::<Registry>() {
        cx.set_global(Registry::default());
    }
    dr_view_peek::init(cx);

    dr_shell::release::before_release(cx, |cx| {
        let views = {
            let reg = cx.default_global::<Registry>();
            reg.frozen = true;
            reg.views.retain(|v| v.upgrade().is_some());
            reg.views.clone()
        };
        let app = cx.to_async();
        async move {
            app.update(|cx| {
                for weak in &views {
                    if let Some(view) = weak.upgrade() {
                        view.update(cx, |v, cx| v.drop_library_handles(cx));
                    }
                }
            });
            Ok(())
        }
        .boxed_local()
    });

    dr_shell::release::after_release(cx, |cx| {
        let next_lib = cx
            .try_global::<dr_shell::Services>()
            .and_then(|s| s.library.clone());
        let views = {
            let reg = cx.default_global::<Registry>();
            reg.frozen = false;
            reg.views.retain(|v| v.upgrade().is_some());
            reg.views.clone()
        };
        for weak in views {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |v, cx| v.rebind_library(next_lib.clone(), cx));
            }
        }
    });

    dr_shell::v3::set_tab_canvas(cx, |host, window, cx| {
        let overview = cx.new(|cx| ElementOverview::new(host, window, cx));
        let header = cx.new(|cx| OverviewHeadEnd::new(overview.downgrade(), window, cx));
        let weak = overview.downgrade();
        let close_weak = overview.downgrade();
        let view = cx.new(|_| TabCanvas { overview, header });
        Rendered::new(view)
            .on_refresh(move |book, cx| {
                let _ = weak.update(cx, |view, cx| view.refresh_snapshot(book, cx));
            })
            .on_close_panel(move |cx| {
                close_weak
                    .update(cx, |view, cx| view.dismiss_one_layer(cx))
                    .unwrap_or(false)
            })
    });
}

struct TabCanvas {
    overview: Entity<ElementOverview>,
    header: Entity<OverviewHeadEnd>,
}

impl Render for TabCanvas {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(self.header.clone()),
            )
            .child(div().flex_1().min_h_0().child(self.overview.clone()))
    }
}

/// Returns the most recently mounted `ElementOverview` entity, if still alive (for tests).
pub fn current(cx: &App) -> Option<Entity<ElementOverview>> {
    cx.try_global::<Registry>()?
        .views
        .iter()
        .rev()
        .find_map(WeakEntity::upgrade)
}
