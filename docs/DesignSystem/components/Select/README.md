# Select

A closed list of options, shown as a field with a chevron. Used in Settings (default sort) and wherever the options come from data or there are more than three.

## Anatomy
- Closed: the `TextField` box (`size-control`, `bg-raised`, `border-1` `line-strong`, `radius-sm`, `space-3` padding) with the value and a `drop-down` icon at `icon-sm` in `text-muted`.
- Open: a popup under it, `space-1` away, as wide as the field: `bg-raised`, `border-1` `line`, `radius-md`, `shadow-popup`, `space-1` padding. Options are `size-control` high, `radius-sm`; the current one is `selection`, the one under the pointer `bg-hover`.

## Do / don't
- Do use `ChoiceButtons` instead when there are two or three fixed options that cannot grow.
- Don't use a Select to run commands: that is a menu (`ContextMenu`).
