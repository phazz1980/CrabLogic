//! Built-in help: the Markdown pages of `help/` (embedded in the program) and their titles.
//! The egui editor and the Tauri editor both show these pages.

/// Pages in the order of the tree: id and Markdown source.
pub const PAGES: &[(&str, &str)] = &[
    ("quickstart", include_str!("../../../help/01-quickstart.md")),
    ("editor", include_str!("../../../help/02-editor.md")),
    ("schema", include_str!("../../../help/03-schema.md")),
    ("library", include_str!("../../../help/04-library.md")),
    (
        "blockeditor",
        include_str!("../../../help/10-block-editor.md"),
    ),
    ("boards", include_str!("../../../help/11-boards.md")),
    ("drivers", include_str!("../../../help/12-drivers.md")),
    ("displays", include_str!("../../../help/13-displays.md")),
    ("lora", include_str!("../../../help/16-lora.md")),
    ("arrays", include_str!("../../../help/17-arrays.md")),
    ("panel", include_str!("../../../help/18-panel.md")),
    ("build", include_str!("../../../help/05-build.md")),
    ("debug", include_str!("../../../help/06-debug.md")),
    ("ai", include_str!("../../../help/07-ai.md")),
    ("errors", include_str!("../../../help/08-errors.md")),
    ("news", include_str!("../../../help/09-news.md")),
    ("report", include_str!("../../../help/14-bug-report.md")),
    ("statistics", include_str!("../../../help/19-statistics.md")),
    (
        "reliability",
        include_str!("../../../help/15-reliability.md"),
    ),
];

/// Markdown of the page `id` for the editor language `lang`, or `None` for an unknown page.
/// shortcut: there are no translations of help/<lang>/ yet, so every language gets the Russian text; add a lookup by `lang` when they appear.
pub fn page(_lang: &str, id: &str) -> Option<&'static str> {
    PAGES
        .iter()
        .find(|(page, _)| *page == id)
        .map(|(_, text)| *text)
}

/// Title of a page: its first `# ` heading, or the id when there is none.
pub fn title<'a>(id: &'a str, text: &'a str) -> &'a str {
    text.lines()
        .find_map(|line| line.strip_prefix("# "))
        .map(str::trim)
        .unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_a_heading_title() {
        for (id, text) in PAGES {
            assert_ne!(title(id, text), *id, "в разделе {id} нет заголовка «# …»");
        }
    }

    #[test]
    fn unknown_page_is_none() {
        assert!(page("ru", "news").is_some());
        assert!(page("ru", "нет-такой").is_none());
    }
}
