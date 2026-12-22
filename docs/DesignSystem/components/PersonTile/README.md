# PersonTile

A person (or an unnamed group of faces) in the People window.

## Anatomy
- `size-tile-sm` wide, `space-2` padding, `radius-md`, items centred.
- Avatar: `size-avatar` round (`radius-full`), the face crop; `bg-active` while it loads. `space-1` extra space under it.
- Name: `text-body`, one line, ellipsis. Count: `text-caption` `text-muted` ("1 photo", "24 photos").
- Unnamed group and "Not in any group": the name in italics and `text-muted`.

## States
- Hover: `bg-hover`. Selected: `selection`, and muted texts turn `text`. Hidden person: `opacity-hidden`. Dropping faces on a person: `border-2` `drop` outline inside.

## Do / don't
- Do sort named people first, then unnamed groups by size.
- Don't show a placeholder silhouette when a face crop exists.
