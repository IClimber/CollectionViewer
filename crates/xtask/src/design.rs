//! Стилі й сталі з токенів дизайн-системи (`crates/cv-app/design/tokens.json`).
//!
//! Токени — єдине місце, де є числа й кольори. Із них виходять CSS для GTK і сталі Rust для
//! того, що віджети малюють і розкладають самі. Приклади дизайн-системи дістають звідси ще й
//! значки програми.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::workspace_root;

/// Крейт, якому належать токени й усе, що з них виходить.
const APP: &str = "crates/cv-app";
const ICONS: &str = "crates/cv-app/resources/icons/scalable/actions";
const HEADER: &str = "Згенеровано `cargo xtask design` із design/tokens.json; руками не правити.";
const THEMES: [&str; 2] = ["dark", "light"];

/// Згенерований файл: шлях від кореня проєкту і вміст.
type Generated = (String, String);

/// Переписує згенеровані файли.
pub(crate) fn write() -> Result<(), String> {
    let root = workspace_root();
    for (path, content) in generate(root)? {
        fs::write(root.join(&path), content).map_err(|error| format!("{path}: {error}"))?;
    }
    Ok(())
}

fn generate(root: &Path) -> Result<Vec<Generated>, String> {
    let source = root.join(APP).join("design/tokens.json");
    let text =
        fs::read_to_string(&source).map_err(|error| format!("{}: {error}", source.display()))?;
    let tokens: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;

    let mut files = vec![
        (format!("{APP}/resources/style/tokens.css"), css(&tokens)?),
        (format!("{APP}/src/tokens.rs"), constants(&tokens)?),
        (
            "docs/DesignSystem/components/icons.css".to_owned(),
            icons_css(&root.join(ICONS), &tokens)?,
        ),
    ];
    for theme in THEMES {
        files.push((
            format!("{APP}/resources/style/{theme}.css"),
            theme_css(&tokens, theme)?,
        ));
    }
    Ok(files)
}

/// Кольори й тінь однієї теми.
fn theme_css(tokens: &Value, theme: &str) -> Result<String, String> {
    let mut css = format!("/* {HEADER} */\n\n:root {{\n");
    for group in ["color", "shadow"] {
        for token in list(&tokens[group]["tokens"])? {
            let value = text(&token["value"][theme])?;
            line(&mut css, text(&token["name"])?, value);
        }
    }
    css.push_str("}\n");
    Ok(css)
}

/// Спільне для обох тем: розміри, відступи, кути, прозорість, шрифти й стилі тексту.
fn css(tokens: &Value) -> Result<String, String> {
    let mut css = format!("/* {HEADER} */\n\n:root {{\n");
    for group in ["spacing", "radius", "border", "size", "opacity"] {
        for token in list(&tokens[group]["tokens"])? {
            line(&mut css, text(&token["name"])?, text(&token["value"])?);
        }
    }
    for (family, fonts) in families(tokens)? {
        line(&mut css, &format!("font-{family}"), fonts);
    }
    for style in styles(tokens)? {
        let name = text(&style["name"])?;
        line(&mut css, &format!("{name}-size"), text(&style["fontSize"])?);
        line(
            &mut css,
            &format!("{name}-line"),
            text(&style["lineHeight"])?,
        );
        line(
            &mut css,
            &format!("{name}-weight"),
            &style["fontWeight"].to_string(),
        );
    }
    css.push_str("}\n");
    Ok(css)
}

fn families(tokens: &Value) -> Result<Vec<(&str, &str)>, String> {
    tokens["type"]["families"]
        .as_object()
        .ok_or("tokens.json: немає шрифтів")?
        .iter()
        .map(|(family, fonts)| Ok((family.as_str(), text(fonts)?)))
        .collect()
}

fn styles(tokens: &Value) -> Result<Vec<&Value>, String> {
    let mut styles = Vec::new();
    for group in list(&tokens["type"]["groups"])? {
        styles.extend(list(&group["styles"])?);
    }
    Ok(styles)
}

fn line(css: &mut String, name: &str, value: &str) {
    let _ = writeln!(css, "  --{name}: {value};");
}

/// Значки програми для прикладів дизайн-системи: у браузері колір тексту може мати лише картинка,
/// вписана в самі стилі.
fn icons_css(icons: &Path, tokens: &Value) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", icons.display());
    let mut files = fs::read_dir(icons)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(failed)?;
    files.sort();

    let (mut pictures, mut classes) = (String::new(), String::new());
    for file in files {
        let name = file
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("cv-")?.strip_suffix("-symbolic"))
            .ok_or_else(|| format!("{}: не cv-…-symbolic.svg", file.display()))?;
        let picture = fs::read_to_string(&file).map_err(failed)?;
        let side = picture
            .split_once("width=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(side, _)| format!("{side}px"))
            .ok_or_else(|| format!("{}: немає width", file.display()))?;
        let token = list(&tokens["size"]["tokens"])?
            .iter()
            .filter(|token| token["value"] == side)
            .filter_map(|token| token["name"].as_str())
            .find(|name| name.starts_with("icon-"))
            .ok_or_else(|| format!("{}: немає такого розміру значка", file.display()))?;
        let picture = picture.trim().replace('"', "'");
        line(
            &mut pictures,
            &format!("ic-{name}"),
            &format!("url(\"data:image/svg+xml,{picture}\")"),
        );
        let _ = writeln!(
            classes,
            ".ic-{name} {{ --ic: var(--ic-{name}); width: var(--{token}); height: var(--{token}); }}"
        );
    }
    Ok(format!(
        "/* Згенеровано `cargo xtask design` із {ICONS}; руками не правити. */\n\n:root {{\n{pictures}}}\n\n{classes}"
    ))
}

/// Відступи, лінії й розміри в пікселях як сталі Rust.
fn constants(tokens: &Value) -> Result<String, String> {
    let mut code = format!("//! Розміри дизайн-системи в пікселях.\n//!\n//! {HEADER}\n");
    for group in ["spacing", "radius", "border", "size"] {
        for token in list(&tokens[group]["tokens"])? {
            let name = text(&token["name"])?;
            let pixels = text(&token["value"])?
                .strip_suffix("px")
                .and_then(|value| value.parse::<i32>().ok())
                .ok_or_else(|| format!("{name}: не цілі пікселі"))?;
            let _ = write!(
                code,
                "\n/// {}\npub const {}: i32 = {pixels};\n",
                text(&token["usage"])?,
                name.replace('-', "_").to_uppercase(),
            );
        }
    }
    Ok(code)
}

fn list(value: &Value) -> Result<&Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("tokens.json: очікувався перелік, а не {value}"))
}

fn text(value: &Value) -> Result<&str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("tokens.json: очікувався рядок, а не {value}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn generated_files_match_the_tokens_and_icons() {
        let root = workspace_root();
        for (path, content) in generate(root).unwrap() {
            let written = fs::read_to_string(root.join(&path)).unwrap_or_default();
            assert!(
                written == content,
                "{path} відстав від токенів чи значків: `cargo xtask design`"
            );
        }
    }
}
