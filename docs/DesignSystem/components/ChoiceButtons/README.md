# ChoiceButtons

Two or three fixed options side by side, exactly one chosen. Used for Search by, Search in, Groups, Faces / Suggestions in People, Theme and Display mode in Settings, and as the view switch in the status bar.

## Anatomy
- One frame: `border-1` `line-strong`, `radius-sm`, `bg-raised`, `size-control` high. Segments are split by a `border-1` `line-strong` line.
- Segment: `space-3` side padding, `text-body` in `text`.
- Chosen segment: `selection` fill and `text-body-strong` weight. The chosen state never relies on colour alone: the weight changes too.
- A segment is as wide as its label in `text-body-strong`, chosen or not: nothing moves when the choice changes.
- Small (view switch): `size-control-sm` high, `space-2` padding, `icon-sm` glyphs.

## States
- Hover on a segment that is not chosen: `bg-hover`. Keyboard focus: `border-2` `accent` ring on the segment.

## Do / don't
- Do put the question as a label above or before it ("Search in"), and keep segment labels short.
- Don't use it for options that come from data or for more than three options (use `Select`), or for an on/off option (use `Checkbox`).
