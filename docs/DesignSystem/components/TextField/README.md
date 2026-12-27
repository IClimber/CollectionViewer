# TextField

One field for every kind of text input: a typed path, search, names in dialogs, numbers, the filter in People.

## Anatomy
- `size-control` high, `space-3` side padding, `bg-raised` fill, `border-1` `line-strong` outline, `radius-sm` corners, `text-body` text.
- Placeholder in `text-muted`. A leading icon (`search`) is `icon-sm` in `text-muted`, `space-2` from the text.
- A clear or history button inside the field is an `IconButton` at `size-control-sm`, flush with the right edge.
- Number field: the value, then − and + as `size-control-sm` icon buttons.
- A label above the field is `text-small` in `text-muted`, `space-1` above it. In forms with a label column (`SettingsCard`) the label sits at the left instead.

## States
- Hover: outline `text-muted`.
- Focus: outline `accent` and a `border-1` `accent` ring around it (2px in total).
- Disabled: `opacity-disabled`.

## Do / don't
- Do write the placeholder as a hint of what to type ("Search Pictures"), never as the label.
- Don't make a field shorter than `size-control` or give it its own colour.
