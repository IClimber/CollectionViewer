# IconButton

A button that shows only an icon. Used in the toolbar, the navigation bar and inside fields and chips.

## Sizes
- `size-control-lg` with an `icon-md` icon: toolbar.
- `size-control` with an `icon-md` icon: navigation bar (back, forward, reload, terminal).
- `size-control-sm` with an `icon-sm` icon: inside a text field, a chip or a tag (clear, remove, history).

## Looks and states
- At rest: no fill and no outline, icon in `text`, corners `radius-sm`.
- Hover: `bg-hover`. Pressed: `bg-active`. A mode that is on (collection open, tags shown in names): `selection`. A button that only runs a command never has it.
- Keyboard focus: `border-2` `accent` ring. Disabled: `opacity-disabled`.

## Split button
- Back and forward (history) and Generate thumbnails (the other ways to generate) carry a narrow part (`space-4` wide, `drop-down` icon at `icon-sm`) joined to the main part with no gap. Both parts hover on their own.

## Do / don't
- Do give every icon button an accessible name and a tooltip (`FloatingHint`) with the same words.
- Don't put an icon that means one thing in one place and another elsewhere.
- Don't use an icon button for the confirming action of a dialog: that is a primary `Button`.
