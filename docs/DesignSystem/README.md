# Design system

CollectionViewer is a desktop file explorer whose collections keep tags in file names. The interface is a quiet grey tool that lets photos and file names carry the colour: one orange accent for what is selected or confirmed, the same control looking the same in every window, and every size taken from a short scale. Build every screen from the tokens and components here; name values by token, never by number or hex.

In the app:

- The tokens are `crates/cv-app/design/tokens.json`, the only place with numbers and colours. `cargo xtask design` makes the styles (`crates/cv-app/resources/style/tokens.css`, `dark.css`, `light.css`) and the Rust constants (`crates/cv-app/src/tokens.rs`) from it; never edit those by hand.
- The look of the components is `crates/cv-app/resources/style/components.css`. A component used in more than one place is one widget in `crates/cv-app/src/widgets`, not markup copied between windows.
- `cargo run -p cv-app --example gallery` shows the widgets of the app in all their states.

Here:

- `components/<name>/README.md` says what a component is for and how it behaves; `preview.html` next to it opens in a browser and shows its states in the dark theme.
- `icons/preview.html` shows all the icons. Their files are in the app: `crates/cv-app/resources/icons/scalable/actions/cv-<name>-symbolic.svg`.
- `components/bundle.css` holds the styles of the previews, `components/icons.css` the icons in the form a style can recolour; `cargo xtask design` makes it from the files.

## Principles

- Content first. Window chrome is grey; colour belongs to thumbnails, faces and the few marks below.
- One look per job. A text field, a button, a selected item or a menu looks the same in the main window, in dialogs, in Search, in People and in Settings.
- Few sizes. Spacing, corners, heights and text come from the scales below. A value that repeats or belongs to the look of a component is a token; a size that belongs to one window only stays in its code (see Size).
- States are layers. Hover, pressed, selected, focused, hidden, dropped and disabled change the same tokens on every component.

## Colour

Both themes, dark (default) and light, define every colour token; a screen switches theme without any other change.

- Surfaces stack in two steps: `bg` for the window, lists, sidebar and dialog bodies; `bg-raised` for what sits on top of it: fields, buttons, cards, popups and menus.
- Interaction adds a layer: `bg-hover` under the pointer, `bg-active` while a button is pressed or its menu is open. `bg-active` also fills what is switched on or entered in a field: the chosen segment, a mode that is on, the current search, tags and people. It is the track of a slider and of progress, and the placeholder of an avatar.
- `selection`, the dark orange, fills the selected item in any list (files, sidebar, people, suggestions) and the selected text of a field. What is only under the pointer is not selected yet and stays grey, a menu item included. Text on `selection` is always `text`: `text-muted` is not readable enough there.
- Lines: `line` divides areas and outlines cards; it is decoration only. `line-strong` outlines every control the user has to find by eye (fields, buttons, choice buttons, checkboxes, chips); it keeps at least 3:1 on both surfaces.
- Text: `text` for names, labels and icons; `text-muted` for everything secondary (list columns, status line, form labels, counts, placeholders), only on `bg`, `bg-raised` and `bg-hover`.
- The one accent, orange:
  - `accent` marks: focus ring, checked checkbox, slider and progress fill. Never text.
  - `accent-fill` fills the primary button, with `on-accent` text; `accent-fill-hover` under the pointer.
  - Apart from `selection`, nothing else is orange. A confirming action is the primary button, not a green one; a risky action is not red.
- `drop` appears only while dragging: a `border-2` outline inside the target.
- Faces: the `face-*` colours are drawn over photos and are the same in both themes. Use them only for face boxes and face avatars.
- Contrast: `text` keeps 4.5:1 on every surface and on `selection`; `text-muted` 4.5:1 on `bg`, `bg-raised` and `bg-hover`; `on-accent` 4.5:1 on `accent-fill`.

## Type

- One family, `ui` (Inter), for all text, file names included.
- Six styles, nothing in between:
  - `text-title` 20/26 semibold: one per window at most (the entry name in Properties).
  - `text-heading` 16/22 semibold: sections (Settings cards, People panels).
  - `text-body` 14/20: the default for controls, menus, file names in lists, sidebar, messages.
  - `text-body-strong` 14/20 semibold: the primary button, the chosen segment, the folders of a path, window titles.
  - `text-small` 12/16: list columns, status line, tile names, field labels, tag chips, hints.
  - `text-caption` 11/14: counts, descriptions under options, sidebar headings.

## Writing

- English, plain and short; no exclamation marks, no emoji.
- Sentence case everywhere: window titles, buttons, menu items, options, headings ("Show hidden files", "Reset to defaults", "Open collection"). The sidebar headings are names of places and keep their capitals (Quick Access, Special Folders, System Drives).
- Labels have no colon at the end ("Search in", "Default sort").
- A command that opens a window asking for more ends with "…" ("People in photo…"); an operation in progress too ("Pasting…"). Use the "…" character.
- Names in messages go in curly quotes: “2024 Carpathians”.
- Buttons are verbs (Save, Search, Replace, Keep both). Where the app asks a yes/no question, Yes / No stay.
- Show file names exactly as on disk, tag block included: `IMG_2041 {#mountains #sunset}.jpg`. A tag elsewhere is lower case: `#tag` in search chips, bare `tag` in the tag field. A person is `@Name`; an unnamed group reads "Unnamed", in italics.
- Numbers: sizes in KiB / MiB with the size unit limit ("3907 KiB"); dates "8/18/2024 8:14 PM"; counts "1 photo" / "24 photos"; parts of a status line joined with " · ".

## Spacing

Six steps: `space-1` 4, `space-2` 8, `space-3` 12, `space-4` 16, `space-6` 24, `space-8` 32.

- `space-1`: inside small groups (icon and label in a chip, toolbar buttons, chips in a tag field), popup padding.
- `space-2`: between related controls, between dialog buttons, between tiles; tile, row and sidebar padding.
- `space-3`: side padding of fields, choice segments and bars; file list padding; between rows of a form.
- `space-4`: dialog and card padding; button side padding; between a label column and its fields.
- `space-6`: between cards and between sections of a window.
- `space-8`: empty states and large groups.

## Shape

- Three corners: `radius-sm` (4) for every control and every item in a list (buttons, fields, chips, rows, menu items, thumbnails, face boxes); `radius-md` (8) for containers (cards, popups, menus, choice frames, tiles, person tiles); `radius-full` for round things (avatars, tracks, the slider thumb). An item closer than `space-1` to the edge of its container, as a choice segment is, follows its corner: `radius-md` less the distance between their edges.
- Lines are `border-1`. `border-2` is for emphasis (focus ring, drop target, face boxes) and for the smallest distance, where `space-1` is too much (choice segments in their frame, the link mark at an edge).
- Only floating things have a shadow, `shadow-popup`: menus, suggestion lists, tooltips and hints. Cards and dialogs are flat.

## Size

- Controls: `size-control` (32) for buttons, fields, selects, choice buttons, search chips and navigation buttons; `size-control-lg` (36) for toolbar buttons; `size-control-sm` (24) inside fields and chips and for tag chips.
- Rows: `size-row` (36) in the list view; `size-row-sm` (28) for sidebar entries and menu items.
- Bars: `size-bar` (48) navigation bar and toolbar; `size-status` (28) status line; `size-footer` (56) dialog footer.
- Content: `size-thumb-xs` (75), `-sm` (100), `-md` (125), `-lg` (150), `-xl` (175) and `-xxl` (200) for the picture box of a tile, whose size the user chooses (see `FileTile`); `size-avatar` (96) in a `size-tile-sm` (128) person tile; `size-face` (64) for the faces of the chosen person in People; `size-avatar-sm` (48) for faces under a photo and in suggestions; `size-icon` (20) for icons in rows and the sidebar; `size-sidebar` (224).
- Not tokens: the size of one window or dialog, the width of one column or field in it, the smallest size of its parts. Each depends on the content of that window alone, so it is a named constant at the top of the file that uses it. When a second place needs the same size for the same reason, it becomes a token.

## States

Every component uses the same layers:

- Hover: `bg-hover`. Fields: outline `text-muted`.
- Pressed, menu open, switched on, entered in a field: `bg-active` (checkbox: `accent`).
- Selected in a list: `selection` (faces: `face-selected`).
- Keyboard focus: a `border-2` `accent` ring; fields turn their outline `accent`. In a file list the ring goes with the selection: while nothing is selected (a folder was just opened), the list itself has the keyboard and no file has a ring. Only Ctrl with an arrow puts the ring on a file that is not selected.
- Drop target: `border-2` `drop` outline inside the item.
- Hidden entry or person: `opacity-hidden` on the whole item.
- Disabled: `opacity-disabled`, no hover.

## Layout

- Main window, top to bottom: navigation bar, toolbar (each `size-bar`, `line` below), then the sidebar (`size-sidebar`, `line` at the right) beside the file list, then the status line (`size-status`, `line` above).
- Dialogs: the operating system draws the title bar. The body has `space-4` padding; the footer is `size-footer` with a `line` above and the buttons at the right, primary last.
- Tool windows (Search, Duplicates, People, Settings, Properties) use the same body and footer; options are grouped in cards (`SettingsCard`) or in a panel with a `line` divider.

## Choosing a control

- Two or three options that are fixed and cannot grow (current folder or whole collection, list or icons, similar picture or face): `ChoiceButtons`.
- Options that come from data, or more than three: `Select`.
- On or off: `Checkbox`. A number on a scale: `Slider`. A command: a button or a menu item, never an option.

## Icons

- Every icon of a button, a field or a list is an SVG file, named after what it means. Each icon-only button has a tooltip with its name.
- Two sizes: `icon-md` (16) in toolbar and navigation buttons, `icon-sm` (12) in fields, chips, menus, list headers and the view switch. An icon is drawn for one of them, on a grid of that many points, and is shown only at that size.
- One hand: lines 1.25 wide with round ends and corners, straight lines on half points where they can be, so that they stay sharp, and none closer to the edge than 1.5. Only dots and the star of a cover are filled.
- An icon has one colour, the colour of the text beside it: `text`, `text-muted` in a field, `on-accent` in a checkbox. In the file it is one filled outline without strokes, because GTK recolours only the fill.
- `cv-folder`, `cv-file` and `cv-drive` in `crates/cv-app/resources/icons` are fallbacks, used when the system gives no icon and there is no thumbnail. They are full-colour: `size-icon` in list rows and the sidebar, the whole picture box on a tile.
- The app icon is one rounded tile made of four quarters without gaps: a photo, a person, a video and a tag, the four things a collection is about. It is multicolour, so don't recolour it. Place it on `bg` or `bg-raised`; it never sits on text.
