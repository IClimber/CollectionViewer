//! Мініатюри й хеші ті самі, що записані у `fixtures/expected`.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use cv_fixtures::{expected_json, root};
use cv_media::error::Error;
use cv_media::still::{Encoding, Still};
use sha2::{Digest, Sha256};

fn image(name: &str) -> PathBuf {
    root().join("corpora/images").join(name)
}

fn hex(p_hash: i64) -> String {
    format!("{p_hash:016x}")
}

fn sum(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

/// Файл, як його назвав би користувач: у корпусі є й типи, яких програма не показує.
fn as_picture(directory: &Path, name: &str) -> PathBuf {
    let copy = directory.join(name).with_extension("jpg");
    fs::copy(image(name), &copy).unwrap();
    copy
}

#[test]
fn thumbnails_and_hashes_are_as_expected() {
    let directory = tempfile::tempdir().unwrap();
    for expected in expected_json("images.json").as_array().unwrap() {
        let name = expected["file"].as_str().unwrap();
        let still = Still::of(&as_picture(directory.path(), name)).unwrap();

        let p_hash = expected["p_hash"].as_str();
        assert_eq!(still.p_hash().ok().map(hex).as_deref(), p_hash, "{name}");

        let preview = still.preview(Encoding::Stored).ok();
        let thumbnail = preview.as_ref().map(|preview| sum(&preview.thumbnail));
        assert_eq!(
            thumbnail.as_deref(),
            expected["thumbnail_sha256"].as_str(),
            "{name}"
        );
        let with_thumbnail = preview.and_then(|preview| preview.p_hash.ok()).map(hex);
        assert_eq!(with_thumbnail.as_deref(), p_hash, "{name}");
    }
}

#[test]
fn a_video_is_seen_by_its_frame() {
    let videos = root().join("corpora/videos");
    // У `short.mp4` немає першої секунди, з якої береться кадр: він дає перший.
    for name in ["long.mp4", "rotated clip.mp4", "twelve.webm", "short.mp4"] {
        let still = Still::of(&videos.join(name)).unwrap();
        let preview = still.preview(Encoding::Stored).unwrap();
        assert_eq!(preview.p_hash.unwrap(), still.p_hash().unwrap(), "{name}");
    }
    let error = Still::of(&videos.join("broken.mp4")).unwrap_err();
    assert!(matches!(error, Error::Video(_)), "{error}");
}

#[test]
fn a_video_shorter_than_its_sound_is_seen_by_its_first_frame() {
    let directory = tempfile::tempdir().unwrap();
    let video = directory.path().join("sound.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=3"])
        .args(["-f", "lavfi", "-i", "sine=duration=20"])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(Still::of(&video).unwrap().p_hash().is_ok());
}

#[test]
fn only_images_and_videos_are_opened() {
    let notes = root().join("corpora/names.txt");
    assert!(matches!(Still::of(&notes), Err(Error::NotMedia)));
}

#[test]
fn a_thumbnail_to_show_has_no_losses() {
    const PNG: &[u8] = b"\x89PNG";
    let still = Still::of(&image("rgb-1024x640-40.jpg")).unwrap();

    assert!(!still.thumbnail(Encoding::Stored).unwrap().starts_with(PNG));
    assert!(
        still
            .thumbnail(Encoding::Lossless)
            .unwrap()
            .starts_with(PNG)
    );
}
