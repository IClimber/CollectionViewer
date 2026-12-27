# PathBar

Where the main window is: every folder of the path is a button, and the whole path can be typed. It stands in the navigation bar and takes its free width.

## Anatomy
- The frame of a `TextField`: `size-control` high, `bg-raised` fill, `border-1` `line-strong` outline, `radius-sm` corners. The folders stand `space-1` from its edges, so the first name starts where the text of a field would.
- A folder: `size-control-sm` high, `space-2` side padding, `radius-sm` corners, `text-body-strong`. The folders above are `text-muted`; the current one, always the last, is `text`.
- Between folders: `/` in `text-muted`. The padding of the folders is the whole distance around it.
- The first folder is the place the path starts from, the nearest of these: the open collection, Home, a drive with its name from the sidebar, Root. It has an icon at `icon-sm` before the name, `space-2` from it: `folder`, `home` or `drive`. What is above that place is not shown.
- The tooltip of a folder is its full path.
- While search results are on screen, the bar shows the state of the search instead of the folders, in `text-body`; what does not fit is cut at the end with an ellipsis.

## Going to a folder
- A click on a folder above opens it, with the folder the window came from selected.
- Files dropped on a folder go into it.

## Typing a path
- A click on the current folder or anywhere else in the bar, or Ctrl+L, puts a `TextField` in its place: the full path of the folder, the cursor at the end, nothing selected, and a `close` button (Cancel) at the right.
- Enter opens the typed path. When it cannot be opened, the field stays with the text to correct.
- Escape, Cancel, or a click elsewhere in the window brings the folders back.

## Too little room
- Names are cut in the middle with an ellipsis: the current one to 28 characters at the shortest, the others to 7.
- When that is not enough, the bar shows its end, with the current folder, and the mouse wheel scrolls it. At a side with more to see the folders fade out over `space-4`.

## States
- Hover: outline `text-muted`; a folder above also gets `bg-hover` and `text`. The current folder gets no fill: like the empty part of the bar, it is a place to type.
- Pressed folder: `bg-active`.
- Keyboard focus: a `border-2` `accent` ring inside the folder.
- Drop target: a `border-2` `drop` outline inside the folder.

## Do / don't
- Do keep the bar as wide and as high while a path is typed: nothing beside it moves.
- Don't show folders below the current one after going up.
