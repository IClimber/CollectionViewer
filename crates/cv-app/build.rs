//! Збирає ресурси вікон: стилі й шаблони.

fn main() {
    glib_build_tools::compile_resources(
        &["resources"],
        "resources/resources.gresource.xml",
        "collection-viewer.gresource",
    );
}
