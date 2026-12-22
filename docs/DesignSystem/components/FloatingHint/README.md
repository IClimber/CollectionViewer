# FloatingHint

A short line of text that floats over the window: tooltips, the drop hint while dragging, and the letters typed to jump to a file.

## Anatomy
- `bg-raised`, `border-1` `line`, `radius-sm`, `shadow-popup`, `space-1` × `space-2` padding, `text-small` in `text`, one line; a longer text ends with an ellipsis.

## Place
- A tooltip: next to its control.
- The drop hint: in the middle of the window. It never follows the pointer.
- The letters typed to jump to a file: at the bottom right of the file list, `space-6` from its right edge and `space-3` from its bottom edge.

## Do / don't
- Do say what will happen ("Move to “Pictures”", "Copy to “Pictures”"), not what is under the pointer.
- Don't put controls inside a hint.
- Don't show tooltips on files and folders.
