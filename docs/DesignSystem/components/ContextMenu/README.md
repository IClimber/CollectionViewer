# ContextMenu

The menu on right-click, and every other menu (Sort, More, history of back and forward, drop menu).

## Anatomy
- Popup: `bg-raised`, `border-1` `line`, `radius-md`, `shadow-popup`, `space-1` padding.
- Item: `size-row-sm` high, `space-3` side padding, `radius-sm`, `text-body`.
- On or off: the box of `Checkbox` before the label, `space-2` between them. All labels of such a menu start after the column of boxes.
- One of several (Sort): the `ascending` or `descending` icon at `icon-sm` before the chosen one, `space-2` before the label. The other labels start at the same place.
- Separator: `border-1` `line`, `space-1` above and below.
- Groups, top to bottom: open, clipboard, delete and rename, collection (tags, duplicates, people), properties.
- More, top to bottom: undo and redo, selection, what the window shows, settings.

## States
- Hover or keyboard highlight: `bg-hover`. Disabled item: `opacity-disabled`.

## Do / don't
- Do name an option the same way in the menu and in Settings.
- Do end an item with "…" when it opens a window that asks for more input.
- Don't put icons in some items and not in others.
