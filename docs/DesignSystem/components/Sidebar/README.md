# Sidebar

The list of places at the left of the main window: Quick Access, Special Folders, System Drives.

## Anatomy
- `size-sidebar` wide, `space-2` padding, a `border-1` `line` divider at the right, on `bg`.
- Heading: `text-caption`, weight 600, `text-muted`, `space-3` above and `space-1` below, aligned with the entry text.
- Entry: `size-row-sm` high, `space-2` side padding, `radius-sm`, an icon of `size-icon` and the name in `text-body`, `space-2` apart.

## States
- Hover: `bg-hover`. The folder that is open: `selection`. Dragging over an entry that accepts a drop: `border-2` `drop` outline inside it.

## Do / don't
- Do keep the order: Quick Access, Special Folders, System Drives.
- Don't shorten names in the middle: cut at the end with an ellipsis and show the full path in a tooltip.
