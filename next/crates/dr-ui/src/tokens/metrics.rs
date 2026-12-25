//! Sizes: type, spacing, radii and the fixed sizes of glass controls, menus
//! and hover cards. From `desktop-typography.css`, `materials.css` (「尺寸」),
//! `index.css` (`--menu-*`) and docs/design-system/surfaces.md.

/// The interface text size setting (外观 → 界面字号). The renderer's sizes
/// are a base plus an increment per step; the default is Standard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextSize {
    Smallest,
    Small,
    #[default]
    Standard,
    Large,
    Largest,
}

impl TextSize {
    pub const ALL: [TextSize; 5] = [
        TextSize::Smallest,
        TextSize::Small,
        TextSize::Standard,
        TextSize::Large,
        TextSize::Largest,
    ];

    /// `--ui-text-increment`.
    pub const fn increment(self) -> f32 {
        match self {
            TextSize::Smallest | TextSize::Small => 0.0,
            TextSize::Standard => 2.0,
            TextSize::Large => 4.0,
            TextSize::Largest => 6.0,
        }
    }

    pub const fn scale(self) -> TypeScale {
        TypeScale::at(self)
    }
}

/// Font sizes and line heights in px for one [`TextSize`]. Text roles
/// (`micro`, `caption`, `secondary`, `body`, `emphasis`, `heading`, `title`)
/// follow the renderer's `--ui-font-*` progression; the smallest setting keeps
/// the Small values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    pub micro: f32,
    pub caption: f32,
    pub secondary: f32,
    pub body: f32,
    pub emphasis: f32,
    pub heading: f32,
    pub title: f32,
    /// Line heights paired with `micro`, `caption`, `body`, and `title`.
    pub line_micro: f32,
    pub line_caption: f32,
    pub line_body: f32,
    pub line_title: f32,
    /// `--ui-control-height`: buttons, fields, selects.
    pub control_height: f32,
    /// `--ui-row-height`: list rows.
    pub row_height: f32,
    /// A menu row (`.menu-surface__item`): 5px padding round one line, 30px
    /// at the smaller sizes, growing with the step.
    pub menu_row: f32,
    /// Menu text: 14px on 20px at the smaller sizes, growing with the step.
    pub menu_text: f32,
    pub menu_line: f32,
    /// A dialog's title (heading role).
    pub dialog_title: f32,
    /// The sidebars' Panel Tab names (the `label` style, workspace.md):
    /// 11.5 / 13 / 15px at the small, standard and large sizes.
    pub label: f32,
}

impl TypeScale {
    pub const STANDARD: TypeScale = TypeScale::at(TextSize::Standard);

    pub const fn at(size: TextSize) -> TypeScale {
        let k = size.increment();
        TypeScale {
            micro: 10.0 + k,
            caption: 12.0 + k,
            secondary: 13.0 + k,
            body: 14.0 + k,
            emphasis: 15.0 + k,
            heading: 16.0 + k,
            title: 18.0 + k,
            line_micro: 14.0 + k,
            line_caption: 16.0 + k,
            line_body: 20.0 + k,
            line_title: 24.0 + k,
            control_height: 28.0 + k,
            row_height: 32.0 + k,
            menu_row: 30.0 + k,
            menu_text: 14.0 + k,
            menu_line: 20.0 + k,
            dialog_title: 16.0 + k,
            label: if k == 0.0 { 11.5 } else { 11.0 + k },
        }
    }

    /// The same step under a finger ([`Density::Touch`]): the prototype's
    /// 16 / 15 / 13 at the standard size, every row at least 44px and every
    /// control 40px (docs/design-system/touch.md, 「尺寸」).
    pub const fn touch(self) -> TypeScale {
        let k = self.body - 16.0;
        TypeScale {
            caption: 13.0 + k,
            line_caption: 18.0 + k,
            line_body: 24.0 + k,
            line_title: 28.0 + k,
            control_height: 40.0 + k,
            row_height: 44.0 + k,
            menu_row: 44.0 + k,
            menu_line: 24.0 + k,
            label: 15.0 + k,
            ..self
        }
    }
}

/// The interface density setting (外观 → 界面紧凑度, r1206; the author:
/// 「左栏各种cell整体spacing 有些宽松。出个设置选项，提供一档compact
/// spacing让整体空白更少更紧凑」). It changes the room the left column
/// leaves round its rows, tiles and frames ([`ColumnSpace`]); the text
/// keeps its size. The default is Standard, as the column was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    #[default]
    Standard,
    /// 「较密」.
    Dense,
    /// Under a finger: the phone shell's, never a choice in Settings.
    Touch,
}

impl Density {
    /// The setting's choices.
    pub const ALL: [Density; 2] = [Density::Standard, Density::Dense];

    /// Drawn for a finger (the phone shell).
    pub const fn is_touch(self) -> bool {
        matches!(self, Density::Touch)
    }

    /// The fixed sizes of glass controls and of a panel header's buttons.
    pub const fn controls(self) -> ControlSize {
        match self {
            Density::Standard | Density::Dense => ControlSize::POINTER,
            Density::Touch => ControlSize::TOUCH,
        }
    }

    /// The setting's value (`appearance.interface_density`).
    pub const fn value(self) -> &'static str {
        match self {
            Density::Standard | Density::Touch => "standard",
            Density::Dense => "dense",
        }
    }

    pub fn from_value(value: &str) -> Density {
        match value {
            "dense" => Density::Dense,
            _ => Density::Standard,
        }
    }

    /// The left column's room at this density.
    pub const fn column(self) -> ColumnSpace {
        match self {
            Density::Standard => ColumnSpace::STANDARD,
            Density::Dense => ColumnSpace::DENSE,
            Density::Touch => ColumnSpace::TOUCH,
        }
    }

    /// Standalone pages' (Settings, All Projects, etc.) spacing at this density
    /// (2026-12-09: interface density applies beyond the left column).
    pub const fn page(self) -> PageSpace {
        match self {
            Density::Standard => PageSpace::STANDARD,
            Density::Dense => PageSpace::DENSE,
            Density::Touch => PageSpace::TOUCH,
        }
    }

    /// Right-rail panels' (Review, Relations, Library, Stats, Agent) spacing at
    /// this density.
    pub const fn rail(self) -> RailSpace {
        match self {
            Density::Standard => RailSpace::STANDARD,
            Density::Dense => RailSpace::DENSE,
            Density::Touch => RailSpace::TOUCH,
        }
    }

    /// Bottom dock panels' (Timeline, plot grid) spacing at this density.
    pub const fn dock(self) -> DockSpace {
        match self {
            Density::Standard => DockSpace::STANDARD,
            Density::Dense => DockSpace::DENSE,
            Density::Touch => DockSpace::TOUCH,
        }
    }
}

/// The fixed sizes of glass controls for a pointer or a finger
/// ([`Density::controls`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlSize {
    /// Every round glass icon button, and a pill in a row with them.
    pub round: f32,
    /// The brush icon inside it.
    pub round_icon: f32,
    /// A panel header's plain icon button, and its icon.
    pub panel: f32,
    pub panel_icon: f32,
}

impl ControlSize {
    pub const POINTER: ControlSize = ControlSize {
        round: glass::ROUND,
        round_icon: glass::ROUND_ICON,
        panel: 24.0,
        panel_icon: 16.0,
    };

    pub const TOUCH: ControlSize = ControlSize {
        round: 40.0,
        round_icon: 20.0,
        panel: 40.0,
        panel_icon: 20.0,
    };
}

/// Shared spacing scale for bottom dock panels (Timeline, plot grid) at one [`Density`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockSpace {
    /// Header bar height (34 standard, 30 dense).
    pub head_height: f32,
    /// Horizontal inset of header and side rails (12 standard, 10 dense).
    pub pad_x: f32,
    /// Unfilled lane / track row height (48 standard, 40 dense).
    pub row_height: f32,
    /// Filled lane / track row height (76 standard, 64 dense).
    pub fill_row_height: f32,
    /// Plot grid cell minimum height (36 standard, 30 dense).
    pub cell_height: f32,
    /// Gap between adjacent header controls (6 standard, 4 dense).
    pub gap: f32,
}

impl DockSpace {
    pub const STANDARD: DockSpace = DockSpace {
        head_height: 34.0,
        pad_x: 12.0,
        row_height: 48.0,
        fill_row_height: 76.0,
        cell_height: 36.0,
        gap: 6.0,
    };

    pub const DENSE: DockSpace = DockSpace {
        head_height: 30.0,
        pad_x: 10.0,
        row_height: 40.0,
        fill_row_height: 64.0,
        cell_height: 30.0,
        gap: 4.0,
    };

    /// Under a finger ([`Density::Touch`]).
    pub const TOUCH: DockSpace = DockSpace {
        head_height: 44.0,
        pad_x: 14.0,
        row_height: 62.0,
        fill_row_height: 116.0,
        cell_height: 44.0,
        gap: 8.0,
    };
}

/// Shared spacing scale for right-rail panels at one [`Density`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailSpace {
    /// Header bar height (40 standard, 34 dense).
    pub head_height: f32,
    /// Horizontal outer inset of rail content (12 standard, 10 dense).
    pub pad_x: f32,
    /// Vertical outer padding of rail content (10 standard, 8 dense).
    pub pad_y: f32,
    /// Horizontal inner padding of cards in the rail (10 standard, 8 dense).
    pub card_pad_x: f32,
    /// Vertical inner padding of cards in the rail (8 standard, 6 dense).
    pub card_pad_y: f32,
    /// Gap between stacked cards or timeline items (10 standard, 7 dense).
    pub card_gap: f32,
    /// Gap between adjacent elements inside a card or control row (6 standard, 4 dense).
    pub item_gap: f32,
    /// Gap between distinct sections or messages (14 standard, 10 dense).
    pub section_gap: f32,
    /// Tight row-level vertical gap (4 standard, 3 dense).
    pub row_gap: f32,
}

impl RailSpace {
    pub const STANDARD: RailSpace = RailSpace {
        head_height: 40.0,
        pad_x: 12.0,
        pad_y: 10.0,
        card_pad_x: 10.0,
        card_pad_y: 8.0,
        card_gap: 10.0,
        item_gap: 6.0,
        section_gap: 14.0,
        row_gap: 4.0,
    };

    pub const DENSE: RailSpace = RailSpace {
        head_height: 34.0,
        pad_x: 10.0,
        pad_y: 8.0,
        card_pad_x: 8.0,
        card_pad_y: 6.0,
        card_gap: 7.0,
        item_gap: 4.0,
        section_gap: 10.0,
        row_gap: 3.0,
    };

    /// Under a finger ([`Density::Touch`]).
    pub const TOUCH: RailSpace = RailSpace {
        head_height: 48.0,
        pad_x: 14.0,
        pad_y: 12.0,
        card_pad_x: 14.0,
        card_pad_y: 12.0,
        card_gap: 12.0,
        item_gap: 8.0,
        section_gap: 18.0,
        row_gap: 6.0,
    };

    /// Right-rail header height adjusted for larger interface text scales.
    pub fn header_height(self, scale: TypeScale) -> f32 {
        self.head_height + (scale.row_height - TypeScale::STANDARD.row_height).max(0.0)
    }
}

/// Spacing for standalone pages (Settings, All Projects, etc.) at one [`Density`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSpace {
    /// Vertical padding of a settings / form row (11 standard, 7 dense).
    pub row_pad_y: f32,
    /// Space above each section heading (26 standard, 16 dense).
    pub section_gap: f32,
    /// Space above a subsection heading inside a slip (14 standard, 9 dense).
    pub sub_heading_top: f32,
    /// How much shorter a standalone rail row is (0 standard, 5 dense).
    pub rail_row_less: f32,
    /// Horizontal padding inside a section slip (18 standard, 14 dense).
    pub slip_pad_x: f32,
    /// Top padding inside a section slip (4 standard, 2 dense; bottom is +2).
    pub slip_pad_top: f32,
    /// Minimum horizontal margin around the content column (40 standard, 28 dense).
    pub page_inset: f32,
    /// Gap between cards on standalone shelf / project grids (14 standard, 10 dense).
    pub card_gap: f32,
}

impl PageSpace {
    pub const STANDARD: PageSpace = PageSpace {
        row_pad_y: 11.0,
        section_gap: 26.0,
        sub_heading_top: 14.0,
        rail_row_less: 0.0,
        slip_pad_x: 18.0,
        slip_pad_top: 4.0,
        page_inset: 40.0,
        card_gap: 14.0,
    };

    pub const DENSE: PageSpace = PageSpace {
        row_pad_y: 7.0,
        section_gap: 16.0,
        sub_heading_top: 9.0,
        rail_row_less: 5.0,
        slip_pad_x: 14.0,
        slip_pad_top: 2.0,
        page_inset: 28.0,
        card_gap: 10.0,
    };

    /// Under a finger ([`Density::Touch`]).
    pub const TOUCH: PageSpace = PageSpace {
        row_pad_y: 12.0,
        section_gap: 24.0,
        sub_heading_top: 14.0,
        rail_row_less: 0.0,
        slip_pad_x: 16.0,
        slip_pad_top: 4.0,
        page_inset: 16.0,
        card_gap: 14.0,
    };
}

/// The left column's room at one [`Density`] (the r1206 prototype's table,
/// Q3 第 2 题: Standard is what the column measured before, Dense the
/// author's 「较密」). Only the left column takes it: its Tab row, the
/// count row under it, and the list and the compact index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnSpace {
    /// How much shorter than [`TypeScale::row_height`] a row of the tree
    /// is (34 → 28 at the standard text size).
    pub row_less: f32,
    /// A row's padding left and right, and from its mark to its name.
    pub cell_pad: f32,
    pub cell_gap: f32,
    /// A name tile's padding above and below, and left and right; the
    /// room between two tiles on a line.
    pub tile_pad_y: f32,
    pub tile_pad_x: f32,
    pub tile_gap: f32,
    /// A line of tiles' room above and below its tiles.
    pub line_pad_y: f32,
    /// One level of the tree's indent, and how far left of the rows a
    /// level deeper a guide runs (under the level's fold arrow).
    pub step: f32,
    pub guide_back: f32,
    /// A frame's distance from the guide it follows, its inside padding,
    /// the room under what is in it, and the room after it.
    pub frame_gap: f32,
    pub frame_inset: f32,
    pub frame_bottom: f32,
    pub frame_after: f32,
    /// The plate of desk a frame's name sits on.
    pub plate: f32,
    /// How much shorter than its standard height a Tab is (26 → 24 at
    /// the standard text size), and its padding left and right.
    pub tab_less: f32,
    pub tab_pad: f32,
    /// The room above the count row.
    pub count_before: f32,
    /// The tree's padding left and right, and above and below.
    pub tree_pad_x: f32,
    pub tree_pad_y: f32,
}

impl ColumnSpace {
    pub const STANDARD: ColumnSpace = ColumnSpace {
        row_less: 0.0,
        cell_pad: 10.0,
        cell_gap: 8.0,
        tile_pad_y: 4.0,
        tile_pad_x: 8.0,
        tile_gap: 4.0,
        line_pad_y: 4.0,
        step: 14.0,
        guide_back: 8.0,
        frame_gap: 8.0,
        frame_inset: 8.0,
        frame_bottom: 8.0,
        frame_after: 10.0,
        plate: 26.0,
        tab_less: 0.0,
        tab_pad: 10.0,
        count_before: 2.0,
        tree_pad_x: 8.0,
        tree_pad_y: 8.0,
    };

    pub const DENSE: ColumnSpace = ColumnSpace {
        row_less: 6.0,
        cell_pad: 8.0,
        cell_gap: 6.0,
        tile_pad_y: 2.0,
        tile_pad_x: 6.0,
        tile_gap: 3.0,
        line_pad_y: 2.0,
        step: 12.0,
        guide_back: 6.0,
        frame_gap: 4.0,
        frame_inset: 6.0,
        frame_bottom: 4.0,
        frame_after: 6.0,
        plate: 24.0,
        tab_less: 2.0,
        tab_pad: 8.0,
        count_before: 0.0,
        tree_pad_x: 6.0,
        tree_pad_y: 4.0,
    };

    /// Under a finger ([`Density::Touch`]).
    pub const TOUCH: ColumnSpace = ColumnSpace {
        row_less: 0.0,
        cell_pad: 10.0,
        cell_gap: 10.0,
        tile_pad_y: 10.0,
        tile_pad_x: 12.0,
        tile_gap: 8.0,
        line_pad_y: 4.0,
        step: 16.0,
        guide_back: 8.0,
        frame_gap: 8.0,
        frame_inset: 10.0,
        frame_bottom: 10.0,
        frame_after: 14.0,
        plate: 40.0,
        tab_less: 0.0,
        tab_pad: 14.0,
        count_before: 4.0,
        tree_pad_x: 8.0,
        tree_pad_y: 8.0,
    };

    /// A row of the tree at text scale `s`.
    pub fn row(&self, s: &TypeScale) -> f32 {
        s.row_height - self.row_less
    }

    /// A name tile's least height at text scale `s` (its name's line and
    /// its padding: 30 standard, 26 dense, at the standard text size).
    pub fn tile(&self, s: &TypeScale) -> f32 {
        s.line_body + 2.0 * self.tile_pad_y
    }

    /// What a tile spends round its name: its padding, its mark and the
    /// gap on either side of it (38 standard, 34 dense). Any less and a
    /// line just full cuts its widest name.
    pub fn tile_chrome(&self) -> f32 {
        2.0 * self.tile_pad_x + 6.0 + 10.0 + 6.0
    }
}

/// Corner radii (surfaces.md, 「形状语法」). Only 1–3px for ordinary things;
/// 16px is for the sheet the author writes on, menus and hover cards.
pub mod radius {
    /// Timeline chapter blocks.
    pub const XS: f32 = 1.0;
    /// The page, buttons, fields, chips, toasts, content cards.
    pub const SM: f32 = 2.0;
    pub const MD: f32 = 3.0;
    /// A menu's inset row.
    pub const MENU_ROW: f32 = 4.0;
    /// Menus, hover cards, the Agent composer and sent messages.
    pub const SHEET: f32 = 16.0;
}

/// Spacing steps in px. The renderer writes pixels directly; these are the
/// values it uses, named by size.
pub mod space {
    pub const S0: f32 = 2.0;
    pub const S1: f32 = 4.0;
    pub const S2: f32 = 6.0;
    pub const S3: f32 = 8.0;
    pub const S4: f32 = 10.0;
    pub const S5: f32 = 12.0;
    pub const S6: f32 = 14.0;
    pub const S7: f32 = 16.0;
    pub const S8: f32 = 20.0;
    pub const S9: f32 = 24.0;
    pub const S10: f32 = 32.0;
}

/// Glass controls (materials.md, 「尺寸」).
pub mod glass {
    /// Every round glass icon button.
    pub const ROUND: f32 = 28.0;
    /// The brush icon inside it.
    pub const ROUND_ICON: f32 = 16.0;
    /// A glass pill in a row with round buttons (a Dock pill).
    pub const PILL_HEIGHT: f32 = ROUND;
    /// The padding of a long pill holding round buttons (the paper's
    /// toolbar): it stands one padding taller on each side, 36px.
    pub const TRAY_PADDING: f32 = 4.0;
    /// `--glass-rim`: how far the bleed reaches in.
    pub const RIM: f32 = 9.0;
    /// A Switch's track and knob.
    pub const SWITCH_W: f32 = 32.0;
    pub const SWITCH_H: f32 = 18.0;
    pub const SWITCH_KNOB: f32 = 14.0;
}

/// Menus and hover cards (interaction.md).
pub mod menu {
    /// One column of actions.
    pub const WIDTH_STANDARD: f32 = 240.0;
    /// Menus holding more: images, lists of objects, forms.
    pub const WIDTH_WIDE: f32 = 320.0;
    /// Settings panels such as relation types.
    pub const WIDTH_SETTINGS: f32 = 420.0;
    /// `--menu-row-inset`.
    pub const ROW_INSET: f32 = 6.0;
    pub const ROW_PAD_Y: f32 = 5.0;
    pub const ROW_PAD_X: f32 = 10.0;
    pub const ICON: f32 = 16.0;
    pub const ICON_GAP: f32 = 10.0;
    /// The list's own padding above the first and below the last row.
    pub const PAD_Y: f32 = 6.0;
    /// `--menu-separator`: a 0.5px hairline, 5px above and below, inset 16px.
    pub const SEPARATOR: f32 = 0.5;
    pub const SEPARATOR_MARGIN: f32 = 5.0;
    pub const SEPARATOR_INSET: f32 = 16.0;
    /// A hover card (all of them are one card).
    pub const HOVER_CARD_WIDTH: f32 = 248.0;
    /// Text in a hover card starts this far in.
    pub const HOVER_CARD_PAD: f32 = 14.0;
    /// The gap between a hover card and the thing it belongs to.
    pub const HOVER_CARD_GAP: f32 = 6.0;
}

/// The workspace's hairlines and corners.
pub mod surface {
    /// A top-level module border, and the hairlines inside a sidebar.
    pub const HAIRLINE: f32 = 0.5;
    /// A 1px drag-drop insertion bar, hover selection ring, or region frame.
    pub const INDICATOR: f32 = 1.0;
    /// The page's corner (`--workspace-corner-radius`).
    pub const PAGE_RADIUS: f32 = 2.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_is_the_renderers_default() {
        let s = TypeScale::STANDARD;
        assert_eq!(s.micro, 12.0);
        assert_eq!(s.caption, 14.0);
        assert_eq!(s.secondary, 15.0);
        assert_eq!(s.body, 16.0);
        assert_eq!(s.title, 20.0);
        assert_eq!(s.control_height, 30.0);
        assert_eq!(s.row_height, 34.0);
        assert_eq!(s.menu_row, 32.0);
        assert_eq!(TypeScale::at(TextSize::Small).menu_row, 30.0);
        assert!(Density::Dense.dock().row_height < Density::Standard.dock().row_height);
        assert!(Density::Dense.dock().head_height < Density::Standard.dock().head_height);
    }

    /// The r1206 prototype's table (Q3 第 2 题), at the standard text size.
    #[test]
    fn the_denser_column_matches_the_prototype() {
        let s = TypeScale::STANDARD;
        let (std, dense) = (Density::Standard.column(), Density::Dense.column());
        assert_eq!((std.row(&s), dense.row(&s)), (34.0, 28.0));
        assert_eq!((std.tile(&s), dense.tile(&s)), (30.0, 26.0));
        assert_eq!(
            (
                std.tile(&s) + 2.0 * std.line_pad_y,
                dense.tile(&s) + 2.0 * dense.line_pad_y
            ),
            (38.0, 30.0)
        );
        assert_eq!((std.tile_chrome(), dense.tile_chrome()), (38.0, 34.0));
        assert_eq!(Density::default(), Density::Standard);
        assert_eq!(Density::from_value("dense"), Density::Dense);
        assert_eq!(Density::from_value("anything"), Density::Standard);
        let (p_std, p_dense) = (Density::Standard.page(), Density::Dense.page());
        assert!(p_dense.row_pad_y < p_std.row_pad_y);
        assert!(p_dense.section_gap < p_std.section_gap);
        assert!(p_dense.rail_row_less > p_std.rail_row_less);
        assert!(p_dense.card_gap < p_std.card_gap);
    }

    /// docs/design-system/touch.md, 「尺寸」, and the phone prototype.
    #[test]
    fn under_a_finger_rows_and_buttons_are_large_enough() {
        for size in TextSize::ALL {
            let s = TypeScale::at(size).touch();
            assert!(s.row_height >= 42.0 && s.menu_row >= 42.0);
        }
        let s = TypeScale::STANDARD.touch();
        assert_eq!((s.body, s.secondary, s.caption), (16.0, 15.0, 13.0));
        assert_eq!((s.row_height, s.menu_row), (44.0, 44.0));
        assert_eq!(Density::Touch.column().tile(&s), s.row_height);
        assert_eq!(Density::Touch.controls().round, 40.0);
        assert_eq!(Density::Standard.controls().round, glass::ROUND);
        // Never one of the setting's choices, nor written into it.
        assert!(!Density::ALL.contains(&Density::Touch));
        assert_eq!(Density::from_value("touch"), Density::Standard);
    }

    #[test]
    fn a_long_pill_is_one_padding_taller_than_its_buttons_on_each_side() {
        assert_eq!(glass::PILL_HEIGHT + 2.0 * glass::TRAY_PADDING, 36.0);
    }
}
