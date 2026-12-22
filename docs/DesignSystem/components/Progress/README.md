# Progress

How far a long operation has gone: paste, move, delete, scans.

## Anatomy
- Bar: `space-2` thick, `radius-full`, track `bg-active`, done part `accent`.
- Above it, the item being processed in `text-small` `text-muted`, cut at the start when too long.
- In a progress dialog the title says what happens ("Pasting…") and the footer has only Cancel.

## Do / don't
- Do show the bar only after the operation has run for a moment, so quick ones do not flash.
- Don't use the bar's colour for anything else on the same screen.
