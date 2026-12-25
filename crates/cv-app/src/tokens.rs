//! Розміри дизайн-системи в пікселях.
//!
//! Згенеровано `cargo xtask design` із design/tokens.json; руками не правити.

/// Gap inside small groups: icon and label, chips in a tag field, toolbar buttons; padding inside a tag field and a popup.
pub const SPACE_1: i32 = 4;

/// Gap between related controls; tile padding and gap between tiles; padding of list rows and the sidebar; gap between dialog buttons.
pub const SPACE_2: i32 = 8;

/// Text field and choice segment side padding; gap between rows of a form; bar side padding; file list padding.
pub const SPACE_3: i32 = 12;

/// Button side padding; dialog and card padding; gap between label column and fields.
pub const SPACE_4: i32 = 16;

/// Gap between cards and between sections of a window.
pub const SPACE_6: i32 = 24;

/// Empty-state padding; space around large groups.
pub const SPACE_8: i32 = 32;

/// Every control: buttons, icon buttons, fields, checkboxes, chips, tags, list rows, sidebar entries, menu items, face boxes, thumbnails.
pub const RADIUS_SM: i32 = 4;

/// Containers: cards, popups and menus, choice frame, icon view tiles, person tiles.
pub const RADIUS_MD: i32 = 8;

/// Round things: avatars, progress and slider tracks, slider thumb.
pub const RADIUS_FULL: i32 = 9999;

/// Every outline and divider.
pub const BORDER_1: i32 = 1;

/// Emphasis: focus ring, drop target, selected face box, face boxes over photos. The smallest distance, where space-1 is too much: choice segments in their frame, the link mark at an edge.
pub const BORDER_2: i32 = 2;

/// Small controls: icon buttons inside fields and chips, tag chips, the view switch in the status bar.
pub const SIZE_CONTROL_SM: i32 = 24;

/// Every standard control: buttons, text fields, selects, choice buttons, search chips, navigation buttons, menu-less option rows.
pub const SIZE_CONTROL: i32 = 32;

/// Toolbar buttons.
pub const SIZE_CONTROL_LG: i32 = 36;

/// List view row.
pub const SIZE_ROW: i32 = 36;

/// Sidebar entry and menu item.
pub const SIZE_ROW_SM: i32 = 28;

/// Navigation bar and toolbar of the main window.
pub const SIZE_BAR: i32 = 48;

/// Status line.
pub const SIZE_STATUS: i32 = 28;

/// Dialog footer with its buttons.
pub const SIZE_FOOTER: i32 = 56;

/// Minimum width of a text button.
pub const SIZE_BUTTON: i32 = 80;

/// Icons in toolbar and navigation buttons.
pub const ICON_MD: i32 = 16;

/// Icons inside fields, chips, menus, list headers, checkboxes and the view switch.
pub const ICON_SM: i32 = 12;

/// File and folder icons in list rows and the sidebar.
pub const SIZE_ICON: i32 = 20;

/// Thumbnail box in the icon view, the smallest size.
pub const SIZE_THUMB_XS: i32 = 75;

/// Thumbnail box in the icon view.
pub const SIZE_THUMB_SM: i32 = 100;

/// Thumbnail box in the icon view.
pub const SIZE_THUMB_MD: i32 = 125;

/// Thumbnail box in the icon view.
pub const SIZE_THUMB_LG: i32 = 150;

/// Thumbnail box in the icon view.
pub const SIZE_THUMB_XL: i32 = 175;

/// Thumbnail box in the icon view, the largest and default size: thumbnails are stored in it.
pub const SIZE_THUMB_XXL: i32 = 200;

/// Person tile.
pub const SIZE_TILE_SM: i32 = 128;

/// Person avatar.
pub const SIZE_AVATAR: i32 = 96;

/// Face avatars under a photo and in suggestions.
pub const SIZE_AVATAR_SM: i32 = 48;

/// Faces of the chosen person in the People window.
pub const SIZE_FACE: i32 = 64;

/// Sidebar width.
pub const SIZE_SIDEBAR: i32 = 224;
