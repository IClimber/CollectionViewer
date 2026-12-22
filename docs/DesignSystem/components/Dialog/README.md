# Dialog

A small window that asks one thing: confirm, choose, or type a name.

## Anatomy
- The title bar belongs to the operating system; its title is the question in a few words, sentence case.
- Body: `space-4` padding, items `space-3` apart, on `bg`. The message is `text-body`.
- A list of names inside the message (conflicts, items to delete) is a box: `bg-raised`, `border-1` `line`, `radius-sm`, `space-2` × `space-3` padding, `text-small`, scrolling past a few lines.
- Footer: `size-footer` high, a `border-1` `line` divider above, `space-4` side padding, buttons at the right `space-2` apart with the primary last. Cancel, when there are other choices, sits at the left.

## Do / don't
- Do make the primary button the safe, most common answer, and put the risky choice next to it as a default button.
- Don't put more than four buttons in a footer.
