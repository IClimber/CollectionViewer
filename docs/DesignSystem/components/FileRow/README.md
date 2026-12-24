# FileRow

An entry in the list view, with its header.

## Anatomy
- Columns: icon (`size-icon`), name (takes the free width), modified, type, size (right-aligned). Columns are `space-3` apart; rows have `space-2` side padding.
- Row: `size-row` high, `radius-sm`. Name in `text-body`, the other columns in `text-small` `text-muted`.
- Header: `size-control` high, `text-small` `text-muted`, a `border-1` `line` below it and `space-1` before the first row. The sorted column is `text` in weight 600 with an `ascending` or `descending` icon.

## States
- Hover: `bg-hover`. Selected: `selection`, and every column turns `text` (muted text is not readable enough on `selection`). Hidden entry: `opacity-hidden`. Drop target: `border-2` `drop` outline inside the row.
- Being renamed: a `RenameField` over the name.
- A symbolic link carries a small `LinkEmblem` on its icon.

## Do / don't
- Do cut long names at the end with an ellipsis. No tooltip on the row.
- Don't use different row heights for files and folders.
