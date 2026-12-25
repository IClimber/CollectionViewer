# ChoiceButtons

Two or three fixed options side by side, exactly one chosen. Used for Search by, Search in, Groups, Faces / Suggestions in People, Theme and Display mode in Settings, and as the view switch in the status bar.

## Anatomy
- One frame: `border-1` `line-strong`, `radius-md`, `bg-raised`, `size-control` high.
- Segments stand `border-2` inside the outer edge of the frame, its line included, and `border-2` apart.
- Segment: corners that follow the frame, `space-3` side padding, `text-body` in `text`, no fill of its own.
- Chosen segment: a block with the `selection` fill, and `text-body-strong` weight. The chosen state never relies on colour alone: only the chosen segment is a block, and the weight changes too.
- A segment is as wide as its label in `text-body-strong`, chosen or not: nothing moves when the choice changes.
- Small (view switch): the same frame `size-control-sm` high, `space-2` side padding of a segment, `icon-sm` icons.

## States
- Hover on a segment that is not chosen: the same block in `bg-hover`. Keyboard focus: `border-2` `accent` ring around the frame; ← and → change the choice.

## Do / don't
- Do put the question as a label above or before it ("Search in"), and keep segment labels short.
- Don't use it for options that come from data or for more than three options (use `Select`), or for an on/off option (use `Checkbox`).
