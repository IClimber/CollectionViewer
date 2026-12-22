//! Стилі й сталі з токенів дизайн-системи (`crates/cv-app/design/tokens.json`).
//!
//! Токени — єдине місце, де є числа й кольори. Із них виходять CSS для GTK і сталі Rust для
//! того, що віджети малюють і розкладають самі.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::workspace_root;

/// Крейт, якому належать токени й усе, що з них виходить.
const APP: &str = "crates/cv-app";
const HEADER: &str = "Згенеровано `cargo xtask design` із design/tokens.json; руками не правити.";
const THEMES: [&str; 2] = ["dark", "light"];

/// Згенерований файл: шлях від кореня крейта і вміст.
type Generated = (String, String);

/// Переписує згенеровані файли.
pub(crate) fn write() -> Result<(), String> {
    let app = workspace_root().join(APP);
    for (path, content) in generate(&app)? {
        fs::write(app.join(&path), content).map_err(|error| format!("{path}: {error}"))?;
    }
    Ok(())
}

fn generate(app: &Path) -> Result<Vec<Generated>, String> {
    let source = app.join("design/tokens.json");
    let text =
        fs::read_to_string(&source).map_err(|error| format!("{}: {error}", source.display()))?;
    let tokens: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;

    let mut files = vec![
        ("resources/style/tokens.css".to_owned(), css(&tokens)?),
        ("src/tokens.rs".to_owned(), constants(&tokens)?),
    ];
    for theme in THEMES {
        files.push((
            format!("resources/style/{theme}.css"),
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
    fn generated_files_match_the_tokens() {
        let app = workspace_root().join(APP);
        for (path, content) in generate(&app).unwrap() {
            let written = fs::read_to_string(app.join(&path)).unwrap_or_default();
            assert!(
                written == content,
                "{path} відстав від токенів: `cargo xtask design`"
            );
        }
    }
}
