//! Зміна тегів одразу в кількох файлів.

use std::collections::HashSet;

use super::tags::{InvalidTag, parse_tags, try_normalize_tag, write_tags};

/// Теги, які є хоч в одній із назв, у порядку появи.
#[must_use]
pub fn tags_of<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    without_repeats(names.into_iter().flat_map(parse_tags))
}

/// Як змінити теги файлів: решту своїх тегів кожен зберігає.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagChange {
    added: Vec<String>,
    removed: HashSet<String>,
}

impl TagChange {
    /// Від тегів, які є хоч в одного з файлів, до набраних для всіх; порожнє серед набраного й
    /// самі `#`, після яких ще нічого немає, пропускаються.
    ///
    /// # Errors
    ///
    /// Усе набране, що тегом бути не може.
    pub fn between(old: &[String], typed: &[String]) -> Result<Self, Vec<String>> {
        let typed = typed.iter().map(|typed| typed.trim());
        let (mut chosen, mut invalid) = (Vec::new(), Vec::new());
        for typed in typed.filter(|typed| !typed.trim_start_matches('#').is_empty()) {
            match try_normalize_tag(typed) {
                Some(tag) => chosen.push(tag),
                None => invalid.push(typed.to_owned()),
            }
        }
        if !invalid.is_empty() {
            return Err(invalid);
        }
        let kept: HashSet<&String> = chosen.iter().collect();
        let removed = old.iter().filter(|tag| !kept.contains(tag));
        let removed = removed.cloned().collect();
        let old: HashSet<&String> = old.iter().collect();
        let mut added = without_repeats(chosen.iter().cloned());
        added.retain(|tag| !old.contains(tag));
        Ok(Self { added, removed })
    }

    /// Теги, яких не було в жодного з файлів.
    #[must_use]
    pub fn added(&self) -> &[String] {
        &self.added
    }

    /// Назва з новими тегами.
    ///
    /// # Errors
    ///
    /// Тег у самій назві виявився недопустимим.
    pub fn apply(&self, name: &str, is_directory: bool) -> Result<String, InvalidTag> {
        let kept = parse_tags(name).into_iter();
        let kept = kept.filter(|tag| !self.removed.contains(tag));
        let tags = without_repeats(kept.chain(self.added.iter().cloned()));
        write_tags(name, tags.iter().map(String::as_str), is_directory)
    }
}

fn without_repeats(tags: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.filter(|tag| seen.insert(tag.clone())).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn owned(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    #[test]
    fn only_what_was_changed_changes_in_names() {
        let names = ["a {#sea #sun}.jpg", "b {#sun #own}.jpg", "c.jpg"];
        let old = tags_of(names);
        assert_eq!(old, ["sea", "sun", "own"]);

        // `sea` прибрали, `Winter` дописали.
        let typed = owned(&["sun", "own", " #Winter ", "", " # ", "sun", "winter"]);
        let change = TagChange::between(&old, &typed).unwrap();
        assert_eq!(change.added(), ["winter"]);
        let changed = names.map(|name| change.apply(name, false).unwrap());
        assert_eq!(
            changed,
            [
                "a {#sun #winter}.jpg",
                "b {#sun #own #winter}.jpg",
                "c {#winter}.jpg"
            ]
        );
    }

    #[test]
    fn all_wrong_tags_are_named() {
        let typed = owned(&["good", "two words", "a/b"]);
        assert_eq!(
            TagChange::between(&[], &typed),
            Err(owned(&["two words", "a/b"]))
        );
    }
}
