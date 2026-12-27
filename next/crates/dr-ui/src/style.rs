//! Small styling helpers shared by the components.

use std::sync::{Arc, OnceLock};

use gpui::{ElementId, FontFeatures, FontWeight, SharedString, Styled, px};

use crate::fonts::Role;

pub trait DrStyled: Styled + Sized {
    /// The family of a text role, and the fallback chain it names
    /// ([`Role::fallbacks`]: on Windows only).
    fn font_role(mut self, role: Role) -> Self {
        if let Some(fallbacks) = role.fallbacks() {
            self.text_style().font_fallbacks = Some(fallbacks);
        }
        self.font_family(role.family())
    }

    /// What every root GPUI draws text under sets: a window's root view,
    /// and the views it draws apart from the window's tree (a drag's
    /// preview). Text under it that names no role is drawn in the interface
    /// face, Drifting Sans; without it GPUI draws such text in its default,
    /// the system's interface font (`.SystemUIFont`: SF Pro on macOS, Segoe
    /// UI on Windows), which the app does not ship (r1206: the island
    /// card's notes, its 「Relations」 and 「Often together」 rows). Floating
    /// cards (`deferred`, `anchored`) are laid out inside the tree and
    /// inherit it.
    fn ui_root(self) -> Self {
        self.font_role(Role::Ui)
    }

    /// A font size on a line height, px.
    fn type_px(self, size: f32, line: f32) -> Self {
        self.text_size(px(size)).line_height(px(line))
    }

    fn weight(self, weight: FontWeight) -> Self {
        self.font_weight(weight)
    }

    /// Enables OpenType tabular figures (`tnum=1`) so proportional UI and serif
    /// numerals align cleanly in counters, stats, and tables without monospace.
    fn tabular_nums(mut self) -> Self {
        static TNUM: OnceLock<FontFeatures> = OnceLock::new();
        let features = TNUM
            .get_or_init(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .clone();
        self.text_style().font_features = Some(features);
        self
    }
}

impl<T: Styled> DrStyled for T {}

/// The id of a part of `parent` (its mark, its card, its list).
pub fn child_id(parent: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(Arc::new(parent.clone()), name.into())
}
