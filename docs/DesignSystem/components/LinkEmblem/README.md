# LinkEmblem

The mark on an entry that is a symbolic link.

## Anatomy
- An arrow (one fixed path, see the preview) in `text` on a `bg-raised` square with a `border-1` `line-strong` outline and `radius-sm` corners.
- On a tile, inside the bottom right corner of the picture; the arrow takes 80% of it. Its size follows the size of the tile:
  - `size-thumb-xxl`, `-xl` and `-lg`: `size-control` square, `space-2` from the corner;
  - `size-thumb-md` and `-sm`: `size-control-sm` square, `space-1` from the corner;
  - `size-thumb-xs`: `space-4` square, `border-2` from the corner.
- On a list icon and on the picture of the Properties window: `space-3` square, `border-2` outside the bottom right corner of the icon; the arrow takes 70% of it.

## Do / don't
- Do show it on every link, including links to folders outside the collection.
- Don't colour it: it must read the same on any thumbnail.
