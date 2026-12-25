//! The relation graph's legend (shared by the canvases that draw
//! relations) and the right sidebar's 「关系」 (RL, `kernel-v5.md` §19).
pub mod force;
pub mod graph_fill;
mod graph_phone;
pub mod legend;
mod look;
pub mod rail;
mod rail_phone;
mod rail_view;

pub use graph_fill::RelationGraph;
pub use rail::RelationsRail;
pub use rail_view::RailHead;

/// Registers the right sidebar's 「关系」 with the shell.
pub fn init(cx: &mut gpui::App) {
    dr_shell::pages::set_relations(cx, rail::make);
    dr_shell::pages::set_relations_fill_width(cx, |body, width, cx| {
        if let Ok(rail) = body.clone().downcast::<RelationsRail>() {
            rail.update(cx, |rail, cx| rail.set_fill_width(width, cx));
        }
    });
    // Esc over the filled graph: its detail card's layers before the fill.
    dr_shell::pages::set_relations_close_panel(cx, |body, cx| {
        body.clone()
            .downcast::<RelationsRail>()
            .is_ok_and(|rail| rail.update(cx, |rail, cx| rail.dismiss_peek(cx)))
    });
}
