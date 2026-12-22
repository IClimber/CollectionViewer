#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn small_faces_are_ignored() {
    // На зменшеному фото екіпажу обличчя менші за 60 точок.
    let crew = cv_fixtures::root().join("corpora/faces/apollo11-crew.jpg");
    let small = Vips::load().unwrap().thumbnail(&crew, 400, Fit::Inside);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("small.jpg");
    std::fs::write(&path, small.unwrap().to_jpeg(95).unwrap()).unwrap();

    let (finder, still) = (FaceFinder::load().unwrap(), Still::of(&path).unwrap());
    assert_eq!(finder.find(&still).unwrap(), []);
    assert_eq!(finder.find_from(&still, 0).unwrap().len(), 3);
}

#[test]
fn the_avatar_stays_inside_the_photo() {
    let photo = working(&cv_fixtures::root().join("corpora/faces/aldrin-1969.jpg")).unwrap();
    let (width, height) = photo.size();
    let corner = Bounds {
        x: width as f32 - 50.0,
        y: height as f32 - 50.0,
        width: 80.0,
        height: 80.0,
    };
    let whole = Bounds {
        x: -100.0,
        y: -100.0,
        width: 1e6,
        height: 1e6,
    };
    for bounds in [corner, whole] {
        assert!(avatar(&photo, bounds).unwrap().starts_with(b"\xff\xd8"));
    }
}
