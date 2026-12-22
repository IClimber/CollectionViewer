# Slider

A number picked on a scale: max distance for duplicates, strictness of face search, grouping in People.

## Anatomy
- Above it, one line: the name in `text-small` `text-muted` at the left and the current value in `text-body-strong`-weight `text` at the right.
- Track: `space-1` thick, `radius-full`, `bg-active`; the part up to the value is `accent`.
- Thumb: `space-4` round, `text` fill with a `border-2` `bg-raised` ring.
- End labels (Looser / Stricter), when the number alone says little, in `text-small` `text-muted`, `space-3` from the track.

## Do / don't
- Do always show the current value as a number.
- Don't squeeze a slider between other controls: it takes the full width of its column. In a bar (People) it keeps its name, value and end labels and a fixed width.
- Face search: the strictness slider stands narrow (150) beside the face avatars, with its name and value and without end labels, so the sample photo keeps its size. The area under the photo has the same height in both search modes.
