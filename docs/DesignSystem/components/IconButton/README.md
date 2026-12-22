# IconButton

A button that shows only a glyph from the `icon` family. Used in the toolbar, the navigation bar and inside fields and chips.

## Sizes
- `size-control-lg` with an `icon-md` glyph: toolbar.
- `size-control` with an `icon-md` glyph: navigation bar (back, forward, reload, terminal).
- `size-control-sm` with an `icon-sm` glyph: inside a text field, a chip or a tag (clear, remove, history).

## Looks and states
- At rest: no fill and no outline, glyph in `text`, corners `radius-sm`.
- Hover: `bg-hover`. Pressed: `bg-active`. A mode that is on (thumbnails shown, collection open): `selection`.
- Keyboard focus: `border-2` `accent` ring. Disabled: `opacity-disabled`.

## Split button
- Back and forward carry a narrow history part (`space-4` wide, `chev` glyph at `icon-sm`) joined to the main part with no gap. Both parts hover on their own.

## Do / don't
- Do give every icon button an accessible name and a tooltip (`FloatingHint`) with the same words.
- Don't put a glyph that means one thing in one place and another elsewhere.
- Don't use an icon button for the confirming action of a dialog: that is a primary `Button`.
