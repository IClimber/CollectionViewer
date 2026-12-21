//! Які файли мають мініатюру.

use cv_core::path;

const IMAGES: [&str; 11] = [
    ".bmp", ".jpg", ".jpeg", ".png", ".gif", ".psd", ".tif", ".tiff", ".jfif", ".webp", ".svg",
];
const VIDEOS: [&str; 19] = [
    ".mkv", ".mp4", ".m2ts", ".3gp", ".webm", ".flv", ".vob", ".wmv", ".mpg", ".mpeg", ".m4v",
    ".rm", ".ts", ".avi", ".mov", ".3gpp", ".rmvb", ".divx", ".mts",
];

/// Зображення чи відео.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    /// Зображення.
    Image,
    /// Відео.
    Video,
}

impl MediaKind {
    /// Вид файла за розширенням; `None` — мініатюри він не має.
    #[must_use]
    pub fn of(path: &str) -> Option<Self> {
        let extension = path::extension(path).to_lowercase();
        if IMAGES.contains(&extension.as_str()) {
            Some(Self::Image)
        } else if VIDEOS.contains(&extension.as_str()) {
            Some(Self::Video)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_tells_the_kind_in_any_case() {
        assert_eq!(MediaKind::of("/a/b.JPG"), Some(MediaKind::Image));
        assert_eq!(MediaKind::of("b.Mp4"), Some(MediaKind::Video));
        assert_eq!(MediaKind::of("/a.jpg/notes.txt"), None);
        assert_eq!(MediaKind::of("jpg"), None);
    }
}
