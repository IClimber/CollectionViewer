//! Розбір назв і блоку тегів.

#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use cv_core::name::tags;

#[test]
fn parsed_tags_match_the_expected_answers() {
    let names = cv_fixtures::corpus("names.txt");
    let reference = cv_fixtures::expected_json("tag-parser.json");
    let expected = reference["parseTags"].as_array().expect("масив");

    assert_eq!(expected.len(), names.len());
    for (index, name) in names.iter().enumerate() {
        let want = cv_fixtures::strings(&expected[index]);
        assert_eq!(tags::parse_tags(name), want, "теги з {name:?}");
    }
}

#[test]
fn name_split_matches_the_expected_answers() {
    let names = cv_fixtures::corpus("names.txt");
    let reference = cv_fixtures::expected_json("tag-parser.json");

    for (key, is_directory) in [("splitFile", false), ("splitDirectory", true)] {
        let expected = reference[key].as_array().expect("масив");
        assert_eq!(expected.len(), names.len(), "{key}");

        for (index, name) in names.iter().enumerate() {
            let want = cv_fixtures::strings(&expected[index]);
            let parts = tags::split_name(name, is_directory);
            assert_eq!(
                [parts.stem, parts.block, parts.extension],
                want.as_slice(),
                "{key}: {name:?}"
            );
        }
    }
}

#[test]
fn writing_tags_matches_the_expected_answers() {
    let names = cv_fixtures::corpus("names.txt");
    let reference = cv_fixtures::expected_json("tag-parser.json");

    let cases: [(&str, &[&str], bool); 3] = [
        ("writeTagsFile", &["sea", "sun"], false),
        ("writeTagsDirectory", &["sea", "sun"], true),
        ("clearTagsFile", &[], false),
    ];

    for (key, written, is_directory) in cases {
        let expected = cv_fixtures::strings(&reference[key]);
        assert_eq!(expected.len(), names.len(), "{key}");

        for (index, name) in names.iter().enumerate() {
            let got = tags::write_tags(name, written.iter().copied(), is_directory)
                .expect("теги в наборі допустимі");
            assert_eq!(got, expected[index], "{key}: {name:?}");
        }
    }
}

#[test]
fn removing_tags_matches_the_expected_answers() {
    let names = cv_fixtures::corpus("names.txt");
    let reference = cv_fixtures::expected_json("tag-parser.json");
    let expected = cv_fixtures::strings(&reference["removeTags"]);

    for (index, name) in names.iter().enumerate() {
        assert_eq!(tags::remove_tags(name), expected[index], "{name:?}");
    }
}

#[test]
fn tag_normalization_matches_the_expected_answers() {
    let raw = cv_fixtures::corpus("tags.txt");
    let reference = cv_fixtures::expected_json("tag-normalize.json");
    let expected = reference["normalize"].as_array().expect("масив");

    assert_eq!(expected.len(), raw.len());
    for (index, input) in raw.iter().enumerate() {
        let ok = expected[index]["ok"].as_bool().expect("ознака");
        let tag = expected[index]["tag"].as_str().expect("тег");

        match tags::try_normalize_tag(input) {
            Some(normalized) => {
                assert!(ok, "{input:?}: тег мав бути відхилений");
                assert_eq!(normalized, tag, "{input:?}");
            }
            None => assert!(!ok, "{input:?}: мав вийти тег {tag:?}"),
        }
    }
}

#[test]
fn tag_block_formatting_matches_the_expected_answers() {
    let raw = cv_fixtures::corpus("tags.txt");
    let reference = cv_fixtures::expected_json("tag-normalize.json");
    let expected = reference["formatOne"].as_array().expect("масив");

    for (index, input) in raw.iter().enumerate() {
        let got = tags::format_tag_block([input.as_str()]).ok();
        let want = expected[index].as_str();
        assert_eq!(got.as_deref(), want, "{input:?}");
    }
}
