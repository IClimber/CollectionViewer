# SearchChip

The last search the user ran. While its results are on screen it is the current search; otherwise a click shows them again, and the forget button drops them.

## Anatomy
- `size-control` high, `border-1` `line-strong`, `radius-sm`, `space-3` padding at the left and `space-1` at the right, `text-body`.
- Text: the query (tags with `#`, people with `@`, plain words as typed), then ` · ` and the number of results.
- A forget button (`close` glyph) as a small `IconButton` at the right.
- Current search: `bg-active` fill and outline, with a `search` glyph before the text.
- The chip sits at the right of the toolbar, before Sort, with a toolbar separator between them. It takes no row of its own, so the file list does not move when the chip appears or goes.

## Do / don't
- Do cut a long query with an ellipsis at 240px, or sooner when the toolbar has less free room; the full text goes into a tooltip. The buttons around the chip never move out of the window.
- Don't show more than one chip: a new search replaces the last one.
