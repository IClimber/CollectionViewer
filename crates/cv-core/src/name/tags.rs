//! Блок тегів у кінці назви: `назва {#тег1 #тег2}.ext`.
//!
//! Теги зберігаються в самій назві файла, тож правила розбору — частина формату колекції.
//! Міняти їх не можна: наявні назви стали б читатися інакше. Правильні відповіді — у
//! `fixtures/expected/tag-parser.json`.
//!
//! Дві тонкощі:
//!
//! - розширення може закінчуватися й перед кінцевим переносом рядка: у назві файла на Linux
//!   він бути може;
//! - пробілом вважається все, що й для [`char::is_whitespace`].

/// Найпоширеніші складені розширення: блок тегів ставиться перед ними цілком.
const COMPOUND_EXTENSIONS: &[&str] = &[
    ".tar.gz",
    ".tar.bz2",
    ".tar.xz",
    ".tar.zst",
    ".tar.lz",
    ".tar.lzma",
    ".tar.z",
    ".min.js",
    ".min.css",
    ".d.ts",
];

/// Символи, яких не може бути в тезі: пробільні, маркер і дужки блоку, заборонені в назві.
pub const INVALID_TAG_CHARS: &[char] =
    &['#', '{', '}', '\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// Тег, який не можна записати в назву файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidTag(pub String);

impl std::fmt::Display for InvalidTag {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Invalid tag: \"{}\".", self.0)
    }
}

impl std::error::Error for InvalidTag {}

/// Назва, поділена на основу, блок тегів і розширення.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameParts<'a> {
    /// Усе до блоку тегів, без пробілів у кінці.
    pub stem: &'a str,
    /// Блок тегів `{#тег}` або порожній рядок.
    pub block: &'a str,
    /// Розширення разом із крапкою або порожній рядок.
    pub extension: &'a str,
}

/// Теги з блоку в назві: у нижньому регістрі, без дублікатів, у порядку появи.
#[must_use]
pub fn parse_tags(file_name: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();

    let Some(block) = find_block(file_name) else {
        return tags;
    };

    for token in file_name[block.tags.clone()].split_whitespace() {
        // Кожен токен починається з '#': його знімаємо.
        let Some(tag) = token.strip_prefix('#') else {
            continue;
        };
        let tag = tag.to_lowercase();
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }

    tags
}

/// Приводить уведений користувачем тег до вигляду, у якому теги зберігаються:
/// без пробілів по краях, без `#` на початку, у нижньому регістрі.
///
/// Повертає [`None`], якщо тег порожній або містить недопустимі символи.
#[must_use]
pub fn try_normalize_tag(raw: &str) -> Option<String> {
    let tag = bare(raw).to_lowercase();
    if !is_valid_tag(&tag) {
        return None;
    }
    Some(tag)
}

/// Набраний тег без пробілів по краях і без `#` на початку.
pub(super) fn bare(typed: &str) -> &str {
    typed.trim().trim_start_matches('#').trim()
}

/// Чи можна записати цей тег у назву файла.
#[must_use]
pub fn is_valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && !tag
            .contains(|symbol: char| symbol.is_whitespace() || INVALID_TAG_CHARS.contains(&symbol))
}

/// Ділить назву на основу, блок тегів і розширення — так само, як їх бачить [`parse_tags`].
///
/// Якщо блок тегів є, розширенням вважається все, що стоїть після нього. Якщо блоку немає,
/// у теки розширення порожнє, а у файла враховуються складені розширення (`.tar.gz`).
#[must_use]
pub fn split_name(name: &str, is_directory: bool) -> NameParts<'_> {
    if let Some(block) = find_block(name) {
        return NameParts {
            stem: name[..block.start].trim_end(),
            block: &name[block.start..block.extension_start],
            extension: &name[block.extension_start..block.extension_end],
        };
    }

    let extension = if is_directory {
        ""
    } else {
        full_extension(name)
    };

    NameParts {
        stem: &name[..name.len() - extension.len()],
        block: "",
        extension,
    }
}

/// Збирає назву з частин, які повертає [`split_name`].
#[must_use]
pub fn join_name(stem: &str, block: &str, extension: &str) -> String {
    if block.is_empty() {
        return format!("{stem}{extension}");
    }
    if stem.is_empty() {
        return format!("{block}{extension}");
    }
    format!("{stem} {block}{extension}")
}

/// Формує блок `{#тег1 #тег2}`, або порожній рядок, якщо тегів немає.
pub fn format_tag_block<'a>(tags: impl IntoIterator<Item = &'a str>) -> Result<String, InvalidTag> {
    let mut block = String::new();
    for tag in tags {
        if !is_valid_tag(tag) {
            return Err(InvalidTag(tag.to_owned()));
        }

        block.push_str(if block.is_empty() { "{#" } else { " #" });
        block.push_str(tag);
    }

    if !block.is_empty() {
        block.push('}');
    }
    Ok(block)
}

/// Перезаписує блок тегів у назві. Теги записуються як є.
///
/// Блок стоїть на місці наявного, а якщо його немає — перед розширенням файла. У теки
/// (і в назві без основи, як `.bashrc`) блок ставиться в кінець.
pub fn write_tags<'a>(
    file_name: &str,
    tags: impl IntoIterator<Item = &'a str>,
    is_directory: bool,
) -> Result<String, InvalidTag> {
    let block = format_tag_block(tags)?;
    let parts = split_name(file_name, is_directory);
    Ok(join_name(parts.stem, &block, parts.extension))
}

/// Прибирає блок тегів разом із пробілами перед ним.
#[must_use]
pub fn remove_tags(file_name: &str) -> String {
    let Some(block) = find_block(file_name) else {
        return file_name.to_owned();
    };

    // Пробіли перед блоком теж частина того, що прибирається.
    let start = file_name[..block.start].trim_end().len();
    let mut result = String::with_capacity(file_name.len());
    result.push_str(&file_name[..start]);
    result.push_str(&file_name[block.extension_start..]);
    result
}

/// Де в назві стоїть блок тегів.
#[derive(Debug, Clone)]
struct Block {
    /// Початок `{`.
    start: usize,
    /// Байтовий проміжок самих тегів усередині дужок, без пробілів по краях.
    tags: std::ops::Range<usize>,
    /// Позиція одразу після `}`: там починається розширення.
    extension_start: usize,
    /// Кінець розширення; усе після нього назва втрачає.
    extension_end: usize,
}

/// Знаходить блок тегів у кінці назви — найлівіший, як це робить `Regex.Match`.
fn find_block(name: &str) -> Option<Block> {
    name.match_indices('{')
        .find_map(|(start, _)| match_block_at(name, start))
}

/// Пробує зібрати блок, що починається з `{` у позиції `start`.
fn match_block_at(name: &str, start: usize) -> Option<Block> {
    let bytes_after_brace = start + '{'.len_utf8();
    let mut position = skip_whitespace(name, bytes_after_brace);

    // Перший тег обов'язковий, далі — скільки завгодно тегів через пробіли.
    let tags_start = position;
    position = match_tag(name, position)?;
    loop {
        let after_spaces = skip_whitespace(name, position);
        if after_spaces == position {
            break; // між тегами має бути хоч один пробіл
        }
        match match_tag(name, after_spaces) {
            Some(next) => position = next,
            None => break,
        }
    }
    let tags_end = position;

    // Закривальна дужка, перед нею можна пробіли.
    let position = skip_whitespace(name, tags_end);
    name.get(position..)?.strip_prefix('}')?;
    let after_brace = position + '}'.len_utf8();

    // Далі або розширення до самого кінця, або одразу кінець назви.
    let extension_end = match_extension(name, after_brace)?;

    Some(Block {
        start,
        tags: tags_start..tags_end,
        extension_start: after_brace,
        extension_end,
    })
}

/// Один тег: `#` і хоча б один символ, що не пробіл, не `#` і не дужка.
fn match_tag(name: &str, position: usize) -> Option<usize> {
    let rest = name.get(position..)?.strip_prefix('#')?;
    let length = rest
        .find(|symbol: char| symbol.is_whitespace() || matches!(symbol, '#' | '{' | '}'))
        .unwrap_or(rest.len());

    if length == 0 {
        return None;
    }
    Some(position + '#'.len_utf8() + length)
}

fn skip_whitespace(name: &str, position: usize) -> usize {
    let Some(rest) = name.get(position..) else {
        return position;
    };
    position + rest.len() - rest.trim_start().len()
}

/// Що стоїть після `}`: або `.` і решта назви без дужок, або нічого.
///
/// Повертає кінець розширення. [`None`] означає, що блок у цьому місці не годиться:
/// після нього є текст, який під розширення не підходить.
fn match_extension(name: &str, after_brace: usize) -> Option<usize> {
    // Крапка й усе до кінця назви, якщо далі немає дужок: `[^{}]*` жадібний, а `$` збігається
    // лише з кінцем назви або з місцем перед кінцевим переносом рядка, тож коротший варіант
    // розширення ніколи не підходить.
    if name[after_brace..].starts_with('.') && !name[after_brace..].contains(['{', '}']) {
        return Some(name.len());
    }

    if is_end(name, after_brace) {
        return Some(after_brace);
    }
    None
}

/// Чи закінчується тут назва: це її кінець або місце перед кінцевим переносом рядка.
fn is_end(name: &str, position: usize) -> bool {
    position == name.len() || (position + 1 == name.len() && name.as_bytes()[position] == b'\n')
}

/// Розширення назви без блоку тегів: складене, якщо назва ним закінчується, інакше останнє.
fn full_extension(name: &str) -> &str {
    for &compound in COMPOUND_EXTENSIONS {
        // Складені розширення — суто ASCII, тож досить порівняти байти.
        if name.len() > compound.len()
            && name.as_bytes()[name.len() - compound.len()..]
                .eq_ignore_ascii_case(compound.as_bytes())
        {
            return &name[name.len() - compound.len()..]; // зберігаємо оригінальний регістр
        }
    }

    // Назва без основи (".bashrc") розширення не має.
    let extension = crate::path::extension(name);
    if extension.len() < name.len() {
        extension
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_lowercased_and_deduplicated() {
        assert_eq!(parse_tags("photo {#Sea #SEA #sun}.jpg"), ["sea", "sun"]);
        assert_eq!(parse_tags("photo {#sea tag}.jpg"), Vec::<String>::new());
        assert_eq!(parse_tags("photo.jpg"), Vec::<String>::new());
    }

    #[test]
    fn the_block_sits_before_the_whole_compound_extension() {
        let parts = split_name("archive.tar.gz", false);
        assert_eq!(parts.stem, "archive");
        assert_eq!(parts.extension, ".tar.gz");

        assert_eq!(
            write_tags("archive.tar.gz", ["sea"], false).as_deref(),
            Ok("archive {#sea}.tar.gz")
        );
    }

    #[test]
    fn a_name_without_a_stem_keeps_its_whole_name() {
        let parts = split_name(".bashrc", false);
        assert_eq!(parts.stem, ".bashrc");
        assert_eq!(parts.extension, "");

        assert_eq!(
            write_tags(".bashrc", ["dotfile"], false).as_deref(),
            Ok(".bashrc {#dotfile}")
        );
    }

    #[test]
    fn removing_tags_takes_the_space_before_them() {
        assert_eq!(remove_tags("photo {#sea}.jpg"), "photo.jpg");
        assert_eq!(remove_tags("a {#x} b {#y}.jpg"), "a {#x} b.jpg");
        assert_eq!(remove_tags("photo.jpg"), "photo.jpg");
    }

    #[test]
    fn an_invalid_tag_is_refused_rather_than_written() {
        assert_eq!(format_tag_block(["a b"]), Err(InvalidTag("a b".to_owned())));
        assert_eq!(
            format_tag_block(["sea", "sun"]).as_deref(),
            Ok("{#sea #sun}")
        );
        assert_eq!(format_tag_block(Vec::<&str>::new()).as_deref(), Ok(""));
    }

    #[test]
    fn user_input_becomes_a_stored_tag() {
        assert_eq!(try_normalize_tag("  ##  Sea  ").as_deref(), Some("sea"));
        assert_eq!(try_normalize_tag("#"), None);
        assert_eq!(try_normalize_tag("se/a"), None);
    }
}
