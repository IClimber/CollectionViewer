# RenameField

The name of a file or folder edited where it stands: a `TextField` over the name in the file list.

## Anatomy
- A focused `TextField`: `bg-raised`, `accent` outline and ring. Its text has the style of the name it covers and stands where the name was, so the name doesn't move when the field opens.
- On a tile: `text-small`, centred, exactly as wide as the tile, the ring drawn inside. The text wraps at the same places as the name. One line makes the field `size-control` high; each further line adds one line of `text-small`, so the field grows down only, and shows the whole name even where the tile cuts it at three lines. It may cover the tile below, but not the bottom edge of the list: there the text scrolls inside the field.
- In a row: `text-body`, one line, `size-control` high, `space-2` side padding, over the name column to its end. A longer name scrolls inside it. The other columns stay as they are.
- The item stays selected under the field.

## Behaviour
- Opens with F2, the toolbar button or the menu item. An item that is not whole on the screen is scrolled into view first; otherwise the list doesn't move.
- The field holds the name as the list shows it, with the tag block or without, and the part before the tag block and the extension is selected.
- With several items selected the field is on the one with the keyboard and holds only that part.
- While the field is open the list doesn't scroll.
- Enter renames and never adds a line; line breaks in pasted text become spaces. Escape, or a click anywhere else, leaves the old name.
- After renaming, the item is selected and has the keyboard, and the list stays where it was, unless the new name moves the item off the screen.

## Do / don't
- Don't make the field wider than the tile or the name column.
- Don't add buttons or a label to the field.
- Don't use it for a new file or folder: that is a `Dialog` with a field.
