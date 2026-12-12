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
pub mod hover_card;
pub mod menu;
pub mod overlay;
pub mod paper;
pub mod range;
pub mod reorder;
pub mod scroll;
pub mod select;
pub mod sheet;
pub mod toggles;
pub mod tooltip;
pub mod traces;

pub use button::{Button, IconButton, PanelIconButton, Seat, Variant};
pub use cell::SandCell;
pub use choice::{DraggedPill, Pill, PillGroup, Segmented};
pub use chrome::{BarHeader, InlineEdit, InlineEditEvent, SectionHeader, SectionStyle};
pub use color::ColorSwatch;
pub use dock::{DockMark, DockTab, TabDock};
pub use feedback::{EmptyState, Loading, NotificationPill, Progress};
pub use hover_card::{CardAction, CardBody, CardKeys, HoverCard};
pub use menu::{Menu, MenuItem, MenuWidth, RowIcon};
pub use overlay::{Align, Dialog, Layer, Place, float, place};
pub use range::{NumberField, Range};
pub use scroll::{scroll_both, scroll_x, scroll_y};
pub use select::{Choice, Select};
pub use sheet::{
    DEFAULT_WIDTH_RATIO, DOCKED_MIN_WIDTH, OnSheetResize, REVIEW_SHEET_MIN_WIDTH, SHEET_MIN_WIDTH,
    SHEET_ROOM_LEFT, SheetPlacement, SheetResizeDrag, WIDTH_MAX, WIDTH_MIN, clamp_width_ratio,
    docked_sheet_wrap, floating_sheet_area, resize_ratio_from_drag, set_sheet_placement,
    sheet_placement, side_sheet_frame, side_sheet_header, toggle_sheet_placement, with_side_sheet,
};
pub use toggles::{ScopeToggle, Switch};
pub use tooltip::{Tooltip, tooltip, tooltip_with_shortcut};
pub use traces::{AddMark, Choices, Leaf, LeafDay, Mount, Seal, Ticks, Traced};
