# Toolbar

The two bars at the top of the main window: the navigation bar and the toolbar.

## Anatomy
- Each bar is `size-bar` high with `space-3` side padding and a `border-1` `line` divider below it. Items sit `space-1` apart.
- Navigation bar: back and forward split buttons, reload, terminal, a divider, the path field (takes the free width), the search field (280px).
- Toolbar: collection tools, file creation, editing tools, then Sort and More at the right. Groups are split by a divider: `border-1` `line`, `space-6` tall, `space-2` margin on each side.
- Without a collection, the collection tools are one button, Open collection: the `open-collection` icon, an open folder. With a collection, Close collection stands in its place, with the `close-collection` icon, the same folder with a cross, and the other tools follow it.
- With a collection, in this order: Close collection, Generate thumbnails with its narrow menu part, Find duplicates, People, Show tags in names.
- Close collection and Show tags in names are modes: they show `bg-active` while the collection is open and the names show their tags. The others are commands and never stay filled.

## Do / don't
- Do keep the order of groups the same in every window that has a toolbar.
- Don't put text buttons in the toolbar except Sort (a ghost `Button`).
- Don't hide a tool by leaving a gap: a tool that does not apply is disabled.
