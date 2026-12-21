#![allow(clippy::unwrap_used)]

use super::*;

/// Точки фото з корпусу, розтягнутого до розміру `width`×`height`.
fn photo(width: c_int, height: c_int) -> Image {
    let original = cv_fixtures::root().join("corpora/images/rgb-1024x640-40.jpg");
    let vips = Vips::load().unwrap();
    vips.stretched(&original, width, height).unwrap()
}

fn assert_one_decode_gives_the_same(path: &Path) {
    // Інакше порівняння нижче нічого не перевіряє.
    let (once, once_sample) = decode_once(path).unwrap().unwrap();
    let separate = thumbnail(path).unwrap();

    assert_eq!(once_sample, sample(path).unwrap(), "{}", path.display());
    let ((width, height), expected) = (once.size(), separate.size());
    assert!((width - expected.0).abs() <= 1 && (height - expected.1).abs() <= 1);
    assert_eq!(once.bands(), separate.bands());
}

#[test]
fn one_decode_gives_the_same_sample_as_a_separate_pass() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("photo.jpg");
    let sizes = [
        // Не діляться на зменшення під час декодування.
        (4764, 3175),
        // На цьому розмірі довільний доступ дає інші точки.
        (5171, 3322),
        (1707, 2560),
        (640, 359),
        // Межі вибору зменшення: 16, 8 і 4 сторони семплу й на точку менше.
        (700, 512),
        (700, 511),
        (400, 256),
        (400, 255),
        (200, 128),
        (200, 127),
        // Без зменшення; мініатюра окремо.
        (100, 80),
    ];
    for (width, height) in sizes {
        std::fs::write(&path, photo(width, height).to_jpeg(85).unwrap()).unwrap();
        assert_one_decode_gives_the_same(&path);
    }

    let path = directory.path().join("photo.png");
    std::fs::write(&path, photo(1920, 1080).to_png().unwrap()).unwrap();
    assert_one_decode_gives_the_same(&path);
}

#[test]
fn a_huge_png_is_not_decoded_into_memory() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("huge.png");
    std::fs::write(&path, photo(5001, 5000).to_png().unwrap()).unwrap();

    assert!(decode_once(&path).unwrap().is_none());
    assert!(thumbnail_and_sample(&path).unwrap().1.is_ok());
}

#[test]
fn an_error_says_what_is_wrong() {
    let path = cv_fixtures::root().join("corpora/names.txt");
    let error = thumbnail(&path).unwrap_err();
    assert!(
        error.to_string().contains("not a known file format"),
        "{error}"
    );
}
