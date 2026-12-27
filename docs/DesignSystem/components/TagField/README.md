# TagField

A text field that holds a list of tags (or people) as chips, with suggestions while typing. Used in Select tags, in Search for tags and people, and in This is.

## Anatomy
- The field box is a `TextField`: `bg-raised`, `border-1` `line-strong`, `radius-sm`, at least `size-control` high. Its padding is `space-1`, so chips sit `space-1` from every edge.
- Chips: `size-control-sm` high, `bg-active` fill, `radius-sm`, `text-small`, a remove button (`close` icon, `IconButton` small) at the right.
- The input follows the last chip and wraps to the next line when the row is full.
- Suggestions: a popup (`bg-raised`, `border-1` `line`, `radius-md`, `shadow-popup`, `space-1` padding) right under the field, `space-1` away. Rows are `size-control` high, `radius-sm`; the one highlighted with the arrow keys is `selection`, the one under the pointer `bg-hover`.

## Behaviour
- Enter or a click adds the highlighted suggestion; Backspace in an empty input removes the last chip, one per press: held down to erase the text, it leaves the chips alone.
- Recently used tags come first in the suggestions.
- Select tags suggests every tag the collection knows, also one that no file has any more; Search only those some file has.

## Do / don't
- Do show tags in lower case, the way they are stored.
- Don't show a `#` before tag names in chips: the field already says these are tags.
