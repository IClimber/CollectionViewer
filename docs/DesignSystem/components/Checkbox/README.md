# Checkbox

An on/off option. Used in Settings, in People (Show hidden) and in the More menu.

## Anatomy
- Box: `space-4` square, `border-1` `line-strong`, `radius-sm`, `bg-raised`.
- Checked: `accent` fill and outline, an `accept` icon in `on-accent` at `icon-sm`.
- Label: `text-body`, `space-2` after the box; the whole row is clickable and at least `size-control` high.
- A description under it is `text-caption` in `text-muted`, aligned with the label.

## Do / don't
- Do phrase the label so that checked means "yes" ("Show hidden files", not "Hide hidden files").
- Don't use a checkbox for a choice between two named options: that is `ChoiceButtons`.
