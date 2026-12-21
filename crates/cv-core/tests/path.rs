//! Робота зі шляхами.

#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use cv_core::path;

#[test]
fn path_tools_match_the_expected_answers() {
    let reference = cv_fixtures::expected_json("path-tools.json");
    let working_directory = reference["workingDirectory"].as_str().expect("тека");

    for case in reference["results"].as_array().expect("масив") {
        let input = case["path"].as_str().expect("шлях");
        let want = |key: &str| case[key].as_str().expect(key);

        assert_eq!(
            path::normalize(input, working_directory),
            want("normalized"),
            "normalize {input:?}"
        );
        assert_eq!(
            path::explode(input).collect::<Vec<_>>(),
            cv_fixtures::strings(&case["exploded"]),
            "explode {input:?}"
        );
        assert_eq!(path::parent(input), want("parent"), "parent {input:?}");
        assert_eq!(path::file_name(input), want("fileName"), "name {input:?}");
        assert_eq!(
            path::extension(input),
            want("extension"),
            "extension {input:?}"
        );
        assert_eq!(
            path::extensions(input).collect::<Vec<_>>(),
            cv_fixtures::strings(&case["extensions"]),
            "extensions {input:?}"
        );
        assert_eq!(
            path::combine(input, "sub"),
            want("combinedWithSub"),
            "combine {input:?} + sub"
        );
        assert_eq!(
            path::combine("/base", input),
            want("subCombinedWith"),
            "combine /base + {input:?}"
        );

        // `<throws>` — шлях, якого не може бути в теці: порожній.
        let relative = match case["relativeToA"].as_str() {
            Some("<throws>") => None,
            other => other,
        };
        assert_eq!(
            path::relative_to("/a", input, working_directory).as_deref(),
            relative,
            "relative {input:?}"
        );
    }
}
