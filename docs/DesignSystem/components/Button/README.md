# Button

A text button. Every text button in the app is this one control, in one of three looks.

## Looks
- **Default**: `bg-raised` fill, `border-1` `line-strong` outline, `text` label, `text-body`. For every action that is not the confirming one.
- **Primary**: `accent-fill` fill and outline, `on-accent` label, `text-body-strong`. Only the confirming action of a dialog (Save, Continue, Yes, Search). At most one per window.
- **Ghost**: no fill and no outline until hovered. Only inside the toolbar, where a row of outlined buttons would be noise (Sort).

## Size
- Height `size-control`, side padding `space-4` (ghost: `space-3`), minimum width `size-button`, corners `radius-sm`.
- An icon before the label is an `icon-sm` glyph with a `space-2` gap.

## States
- Hover: `bg-hover` (primary: `accent-fill-hover`). Pressed: `bg-active`.
- Keyboard focus: `border-2` `accent` ring outside the button.
- Disabled: `opacity-disabled`, no hover.

## Placement
- In a dialog footer the buttons sit at the right, `space-2` apart, primary last. A button that resets or leaves the dialog in another way (Reset to defaults) sits at the left of the footer.

## Do / don't
- Do use a verb for the label (Save, Search, Replace). Keep the app's Yes / No where the question asks for them.
- Don't colour a button by meaning (no green Save, no red Delete): the primary look is the only emphasis.
