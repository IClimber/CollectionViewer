# SettingsCard

A group of related options in Settings, and any other form with a label column.

## Anatomy
- Card: `bg-raised`, `border-1` `line`, `radius-md`, `space-4` padding, items `space-3` apart.
- Heading: `text-heading`.
- Form: two columns, labels 200px wide in `text-body` `text-muted`, fields in the second column; `space-4` between the columns and `space-2` between rows.
- A checkbox with no label of its own sits in the second column, so all controls start on one line.
- Cards are `space-6` apart.

## Do / don't
- Do write labels without a colon at the end.
- Don't mix label positions in one card (left column here, labels above fields in dialogs).
