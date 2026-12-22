//! Прив'язки до libvips, мініатюри, семпл і `p_hash`, кадр відео, ONNX Runtime, обличчя.
//!
//! [`still::Still`] — нерухоме зображення файла: він сам або кадр відео. З нього робиться все
//! інше.
//!
//! libvips вантажиться з першим зображенням. У програмі з вікнами це має бути після
//! ініціалізації GTK: у libvips власний `GLib`, і системний мусить з'явитися раніше за нього.

mod beside;
mod cosines;
pub mod error;
pub mod faces;
pub mod kind;
pub mod p_hash;
mod reduce;
pub mod still;
mod video;
mod vips;
