# FaceBox

A face found on a photo, drawn over the photo, and the same face as a round avatar under it.

## Anatomy
- Box over the photo: `border-2` `face-outline`, `radius-sm`, no fill.
- Avatar under the photo: `size-avatar-sm` round, with a `border-2` ring.
- The photo itself has `radius-sm` corners.

## States
- Hover: outline `face-hover-outline`, fill `face-hover-fill`. Selected: outline `face-selected`, fill `face-selected-fill`; its avatar ring is `face-selected`. Avatar hover: ring `line-strong`.

## Do / don't
- Do keep the face-* colours the same in both themes: they sit on photos, not on the window.
- Don't use the face colours anywhere else.
