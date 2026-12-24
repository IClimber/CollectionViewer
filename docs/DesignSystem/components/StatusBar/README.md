# StatusBar

The line at the bottom of the main window.

## Anatomy
- `size-status` high, `space-3` side padding, a `border-1` `line` divider above, `text-small` in `text-muted`. Parts are `space-3` apart.
- Left: the number of items; then the selection and its size.
- In search results: the path of the selected entry inside the collection, after a `border-1` `line` divider.
- Right: the view switch, small `ChoiceButtons` with the `list-view` and `icon-view` icons.

## Do / don't
- Do write sizes the way the rest of the app does (KiB up to the size unit limit).
- Don't put actions in the status line other than the view switch.
