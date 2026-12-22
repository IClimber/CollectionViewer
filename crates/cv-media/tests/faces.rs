//! Обличчя ті самі, що записані у `fixtures/expected`. Фото — NASA, див. `fixtures/corpora/faces/README.md`.

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use cv_fixtures::faces::dot;
use cv_fixtures::{expected_json, root};
use cv_media::error::Error;
use cv_media::faces::{Face, FaceFinder, Vector, avatar_of, disable_telemetry};
use cv_media::still::Still;
use sha2::{Digest, Sha256};

fn photo(name: &str) -> PathBuf {
    root().join("corpora/faces").join(name)
}

/// Обличчя зліва направо.
fn faces(name: &str) -> Vec<Face> {
    let still = Still::of(&photo(name)).unwrap();
    let mut faces = FaceFinder::load().unwrap().find(&still).unwrap();
    faces.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
    faces
}

fn face(name: &str) -> Face {
    let [face] = faces(name).try_into().unwrap();
    face
}

/// Числа, записані бітами.
fn numbers(hex: &serde_json::Value) -> Vec<f32> {
    let digits = hex.as_str().unwrap().as_bytes().chunks(8);
    digits
        .map(|digits| {
            let digits = std::str::from_utf8(digits).unwrap();
            f32::from_bits(u32::from_str_radix(digits, 16).unwrap())
        })
        .collect()
}

#[test]
fn faces_are_as_expected() {
    let finder = FaceFinder::load().unwrap();
    for expected in expected_json("faces.json").as_array().unwrap() {
        let name = expected["file"].as_str().unwrap();
        let found = finder.find(&Still::of(&photo(name)).unwrap()).unwrap();
        let expected = expected["faces"].as_array().unwrap();
        assert_eq!(found.len(), expected.len(), "{name}");
        for (face, expected) in found.iter().zip(expected) {
            let bounds = &face.bounds;
            let bounds = [bounds.x, bounds.y, bounds.width, bounds.height];
            assert_eq!(bounds.as_slice(), numbers(&expected["bounds"]), "{name}");
            assert_eq!(
                face.landmarks.as_flattened(),
                numbers(&expected["landmarks"])
            );
            assert_eq!([face.score].as_slice(), numbers(&expected["score"]));
            assert_eq!(i64::from(face.size), expected["size"].as_i64().unwrap());

            let vector = Vector::try_from(numbers(&expected["vector"])).unwrap();
            assert!(dot(&face.vector, &vector) > 0.999_999, "{name}");

            let mut sum = String::new();
            for byte in Sha256::digest(&face.avatar) {
                write!(sum, "{byte:02x}").unwrap();
            }
            assert_eq!(sum, expected["avatar_sha256"].as_str().unwrap(), "{name}");
        }
    }
}

#[test]
fn faces_of_the_crew_match_their_portraits() {
    let crew = faces("apollo11-crew.jpg");
    let portraits = ["armstrong-1969.jpg", "collins-1969.jpg", "aldrin-1969.jpg"].map(face);
    assert_eq!(crew.len(), 3);
    for (i, member) in crew.iter().enumerate() {
        for (j, portrait) in portraits.iter().enumerate() {
            let similarity = dot(&member.vector, &portrait.vector);
            let is_right = if i == j {
                similarity >= 0.6
            } else {
                similarity <= 0.35
            };
            assert!(is_right, "{i}/{j}: {similarity}");
        }
    }
}

#[test]
fn a_person_is_recognized_years_apart() {
    let [armstrong, younger, collins] = [
        "armstrong-1969.jpg",
        "armstrong-1958.jpg",
        "collins-1969.jpg",
    ]
    .map(|name| face(name).vector);
    let [with_scott, scott] = <[Face; 2]>::try_from(faces("gemini8-armstrong-scott.jpg")).unwrap();
    let [young, with_young] = <[Face; 2]>::try_from(faces("gemini10-young-collins.jpg")).unwrap();

    assert!(dot(&younger, &armstrong) >= 0.45);
    assert!(dot(&with_scott.vector, &armstrong) >= 0.4);
    assert!(dot(&with_young.vector, &collins) >= 0.6);
    assert!(dot(&scott.vector, &armstrong) <= 0.3);
    assert!(dot(&young.vector, &collins) <= 0.3);
}

#[test]
fn a_photo_is_turned_as_it_is_shown() {
    let (expected, turned) = (face("aldrin-1969.jpg"), face("aldrin-1969-rotated.jpg"));
    assert!((expected.bounds.x - turned.bounds.x).abs() < 0.02);
    assert!((expected.bounds.y - turned.bounds.y).abs() < 0.02);
    assert!((expected.bounds.width - turned.bounds.width).abs() < 0.02);
    assert!(dot(&expected.vector, &turned.vector) >= 0.98);
}

#[test]
fn an_avatar_made_again_is_the_same() {
    let still = Still::of(&photo("armstrong-1958.jpg")).unwrap();
    let face = face("armstrong-1958.jpg");
    assert_eq!(avatar_of(&still, face.bounds).unwrap(), face.avatar);
}

#[test]
fn a_picture_without_people_has_no_faces() {
    let still = Still::of(&root().join("corpora/images/rgb-1024x640-40.jpg")).unwrap();
    assert_eq!(FaceFinder::load().unwrap().find(&still).unwrap(), []);
}

#[test]
fn an_unreadable_file_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("broken.jpg");
    fs::write(&path, "not an image").unwrap();
    let error = FaceFinder::load().unwrap().find(&Still::of(&path).unwrap());
    assert!(matches!(error, Err(Error::Image(_))), "{error:?}");
}

#[test]
fn threads_share_a_finder() {
    let finder = FaceFinder::load().unwrap();
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let still = Still::of(&photo("apollo11-crew.jpg")).unwrap();
                assert_eq!(finder.find(&still).unwrap().len(), 3);
            });
        }
    });
}

#[test]
fn telemetry_cannot_be_disabled_once_there_are_threads() {
    // Тести самі йдуть у потоках.
    assert!(disable_telemetry().is_err());
}

/// Без вимкнення ONNX Runtime під'єднується до Microsoft секунд за дев'ять.
#[test]
#[ignore = "takes two minutes"]
fn nothing_is_sent_after_faces_are_found() {
    assert_eq!(faces("apollo11-crew.jpg").len(), 3);
    let start = Instant::now();
    while start.elapsed() < Duration::from_mins(2) {
        assert_eq!(remote_addresses(), BTreeSet::new());
        thread::sleep(Duration::from_millis(100));
    }
}

/// Адреси інших машин, з якими з'єднаний цей процес.
fn remote_addresses() -> BTreeSet<String> {
    let descriptors = fs::read_dir("/proc/self/fd").unwrap();
    let sockets: BTreeSet<String> = descriptors
        .filter_map(|entry| fs::read_link(entry.unwrap().path()).ok())
        .filter_map(|link| {
            let link = link.to_str()?.strip_prefix("socket:[")?;
            Some(link.strip_suffix(']')?.to_owned())
        })
        .collect();
    ["/proc/self/net/tcp", "/proc/self/net/tcp6"]
        .iter()
        .flat_map(|table| {
            fs::read_to_string(table)
                .unwrap()
                .lines()
                .skip(1)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let (address, port) = columns[2].split_once(':')?;
            // 127.0.0.1 і ::1.
            let is_local = address.ends_with("7F") && address.len() == 8
                || address == "00000000000000000000000001000000";
            (sockets.contains(columns[9]) && port != "0000" && !is_local)
                .then(|| columns[2].to_owned())
        })
        .collect()
}
