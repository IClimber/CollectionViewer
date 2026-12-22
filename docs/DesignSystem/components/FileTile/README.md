# FileTile

An entry in the icon view: a thumbnail or icon with the name under it.

## Anatomy
- `size-tile` wide, `space-2` padding, `radius-md`, `space-2` gap between the picture and the name.
- Picture box: `size-thumb` square; the thumbnail keeps its proportions and is centred, its corners `radius-sm`. Folders and files without a thumbnail show their icon over the whole box.
- Name: `text-small`, centred, up to three lines, then an ellipsis. The tag block stays part of the name.
- Tiles sit `space-2` apart; the list has `space-3` padding.

## States
- Hover: `bg-hover`. Selected: `selection` (text stays `text`). Hidden entry: `opacity-hidden` on the whole tile. Drop target while dragging: `border-2` `drop` outline inside the tile.
- Being renamed: a `RenameField` over the name.
- A symbolic link carries a `LinkEmblem` at the bottom right of the picture.

## Do / don't
- Do keep every tile the same width, so columns line up.
- Don't crop thumbnails to a square.
- Don't show a tooltip on the tile.
