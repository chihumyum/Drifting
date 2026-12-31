//! The components every view is built from (docs/design-system/components.md).

use std::rc::Rc;

use gpui::{AnyElement, App, Window};

/// Callbacks the components take.
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
pub type OnIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type Build = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub mod button;
pub mod cell;
pub mod choice;
pub mod chrome;
pub mod color;
pub mod dock;
pub mod feedback;
mod glide;
pub mod hover_card;
pub mod menu;
pub mod overlay;
pub mod paper;
mod pill_row;
pub mod range;
pub mod reflow;
pub mod reorder;
mod scroll;
pub mod select;
pub mod sheet;
mod sliding;
pub mod toggles;
pub mod tooltip;
pub mod traces;

pub use button::{Button, IconButton, PanelIconButton, Seat, Variant};
pub use cell::SandCell;
pub use choice::{
    DraggedPill, PILL_COVER, PILL_GAP, Pill, PillGroup, PillWave, Segmented, reveal_x,
};
pub use chrome::{BarHeader, InlineEdit, InlineEditEvent, SectionHeader, SectionStyle};
pub use color::ColorSwatch;
pub use dock::{DockMark, DockTab, TabDock};
pub use feedback::{EmptyState, Loading, NotificationPill, Progress};
pub use glide::RowGlide;
pub use hover_card::{CardAction, CardBody, CardKeys, HoverCard};
pub use menu::{Menu, MenuItem, MenuWidth, RowIcon};
pub use overlay::{Align, Dialog, Layer, Place, float, place};
pub use pill_row::{PillRow, reveal_pill_at};
pub use range::{NumberField, Range};
pub use reflow::{Placed, Reflow, ReflowAnchor, on_second_click};
pub use scroll::{
    before_items, caret_push, keeps_caret, scroll_both, scroll_inside, scroll_within, scroll_x,
    scroll_x_inside, scroll_y,
};
pub use select::{Choice, Select};
pub use sheet::{
    CANVAS_MIN_WIDTH, DEFAULT_WIDTH_RATIO, OnSheetResize, REVIEW_SHEET_MIN_WIDTH, SHEET_MIN_WIDTH,
    SheetResizeDrag, SideSheet, WIDTH_MAX, WIDTH_MIN, clamp_width_ratio, column_edge,
    column_width_from_drag, resize_ratio_from_drag, side_sheet_frame, side_sheet_header,
    side_sheet_page, side_sheet_width, with_side_sheet,
};
pub use sliding::Sliding;
pub use toggles::{ScopeToggle, Switch};
pub use tooltip::{Tooltip, tooltip, tooltip_with_shortcut};
pub use traces::{AddMark, Choices, Leaf, LeafDay, Mount, Seal, Ticks, Traced};
