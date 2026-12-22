# ContextMenu

The menu on right-click, and every other menu (More, history of back and forward, drop menu).

## Anatomy
- Popup: `bg-raised`, `border-1` `line`, `radius-md`, `shadow-popup`, `space-1` padding.
- Item: `size-row-sm` high, `space-3` side padding, `radius-sm`, `text-body`.
- Separator: `border-1` `line`, `space-1` above and below.
- Groups, top to bottom: open, clipboard, delete and rename, collection (tags, duplicates, people), properties.

## States
- Hover or keyboard highlight: `bg-hover`. Disabled item: `opacity-disabled`.

## Do / don't
- Do end an item with "…" when it opens a window that asks for more input.
- Don't put icons in some items and not in others.
