# FileTile

An entry in the icon view: a thumbnail or icon with the name under it.

## Anatomy
- As wide as the picture box with `space-2` padding on each side, `radius-md`, `space-2` gap between the picture and the name.
- Picture box: a square of one of the six sizes below; the thumbnail keeps its proportions and is centred, its corners `radius-sm`. Folders and files without a thumbnail show their icon over the whole box.
- Name: `text-small`, centred, up to three lines, then an ellipsis, at every size. A word that is too long continues on the next line without a hyphen. The tag block stays part of the name.
- Tiles sit `space-2` apart; the list has `space-3` padding.

## Sizes

| Picture box | Picture | Tile | Between tiles | Around the list | `LinkEmblem` |
| --- | --- | --- | --- | --- | --- |
| `size-thumb-xxl` | 200 | 216 | 8 | 12 | 32 |
| `size-thumb-xl` | 175 | 191 | 8 | 12 | 32 |
| `size-thumb-lg` | 150 | 166 | 8 | 12 | 32 |
| `size-thumb-md` | 125 | 141 | 8 | 12 | 24 |
| `size-thumb-sm` | 100 | 116 | 8 | 12 | 24 |
| `size-thumb-xs` | 75 | 91 | 8 | 12 | 16 |

- Only the picture, the width of the tile and the emblem change; padding, gaps, corners and the name stay the same.
- `size-thumb-xxl` is the default and the largest: thumbnails are stored in this size, a larger one would be blurred.
- Ctrl with the mouse wheel changes the size, one step for a notch: up makes the tiles larger, down smaller. At the last size nothing happens, and the list doesn't scroll. While a name is edited the size stays.
- The list stays at the same place: it still shows the files that were on the screen, as many as fit. What is selected stays selected.
- All folders have the same size, and the app remembers it.

## States
- Hover: `bg-hover`. Selected: `selection` (text stays `text`). Hidden entry: `opacity-hidden` on the whole tile. Drop target while dragging: `border-2` `drop` outline inside the tile.
- Being renamed: a `RenameField` over the name.
- A symbolic link carries a `LinkEmblem` on the bottom right of the picture.

## Do / don't
- Do keep every tile the same width, so columns line up.
- Don't crop thumbnails to a square.
- Don't show a tooltip on the tile.
