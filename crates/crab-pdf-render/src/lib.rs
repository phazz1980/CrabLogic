//! Compiles the Typst markup made by `crab-pdf` into a PDF.
//!
//! Typst is large (~35 MB), so it lives only in the `crablogic-pdf` executable;
//! the other programs start it as a helper. Fonts are not bundled with Typst:
//! the system fonts with Cyrillic are used (Windows always has Segoe UI).

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use typst_embed::{FontSet, RenderEnvironment, RenderError};

/// Placeholder of the font list in the markup, see `crab_pdf::source`.
const FONTS_TOKEN: &str = "font: FONTS";
/// Placeholder of the font list of the schematic sheets: the drawing font first, then the system
/// ones.
const GOST_FONTS_TOKEN: &str = "font: GOST_FONTS";

/// OpenGost Type B (GOST 2.304 type B, SIL OFL 1.1, see `fonts/README.md`): the drawing font that
/// GOST IEC 61082-1 5.11 asks for. Always present, so the sheets look the same on every computer.
const GOST_FONT: &[u8] = include_bytes!("../fonts/OpenGostTypeB-Regular.ttf");
/// Its family name.
const GOST_FAMILY: &str = "OpenGost Type B";

/// Fonts of this computer that have Cyrillic: (family, regular file, bold file).
const SYSTEM_FONTS: [(&str, &str, &str); 2] = [
    ("Tahoma", "tahoma.ttf", "tahomabd.ttf"),
    ("Segoe UI", "segoeui.ttf", "segoeuib.ttf"),
];

/// Renders the markup to PDF bytes; the error is a short text for the user.
pub fn render(source: &str) -> Result<Vec<u8>, String> {
    let project = typst_embed::Project::from_source(prepare(source));
    let pdf = typst_embed::render_pdf(&project, environment()).map_err(describe)?;
    Ok(pdf.bytes().to_vec())
}

/// Puts the font lists into the markup.
fn prepare(source: &str) -> String {
    source
        // Only the first one: the tokens stand in the prelude, user text may repeat them later.
        .replacen(FONTS_TOKEN, &format!("font: {}", font_list(false)), 1)
        .replacen(GOST_FONTS_TOKEN, &format!("font: {}", font_list(true)), 1)
}

/// Typst reports errors as a list; the first lines are enough to find the cause.
fn describe(e: RenderError) -> String {
    match e {
        RenderError::Diagnostics(list) => list
            .iter()
            .take(3)
            .map(|d| d.message().to_owned())
            .collect::<Vec<_>>()
            .join("; "),
        other => other.to_string(),
    }
}

/// System fonts found on this computer, as (family, file contents).
fn system_fonts() -> &'static [(&'static str, Vec<u8>)] {
    static FONTS: OnceLock<Vec<(&'static str, Vec<u8>)>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let dir = std::env::var_os("WINDIR")
            .map(|w| PathBuf::from(w).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
        let mut found = Vec::new();
        for (family, regular, bold) in SYSTEM_FONTS {
            // Typst fails on an unknown family, so only fonts that were read are listed.
            if let Ok(data) = fs::read(dir.join(regular)) {
                found.push((family, data));
                found.extend(fs::read(dir.join(bold)).ok().map(|d| (family, d)));
            }
        }
        found
    })
}

/// Typst array of the font families that were found; with `drawing` the drawing font comes first.
fn font_list(drawing: bool) -> String {
    let mut names: Vec<&str> = Vec::new();
    if drawing {
        names.push(GOST_FAMILY);
    }
    for (family, _) in system_fonts() {
        if !names.contains(family) {
            names.push(family);
        }
    }
    let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    format!("({})", quoted.join(", "))
}

fn environment() -> &'static RenderEnvironment {
    static ENV: OnceLock<RenderEnvironment> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut files: Vec<Vec<u8>> = system_fonts().iter().map(|(_, d)| d.clone()).collect();
        files.push(GOST_FONT.to_vec());
        RenderEnvironment::builder()
            .font_set(FontSet::from_font_files(files))
            .build()
            .expect("render environment without packages is always valid")
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crab_core::{Library, Project};

    #[test]
    fn renders_pump_example() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (lib, _) = Library::load(root.join("library")).unwrap();
        let project = Project::load(root.join("examples/pump")).unwrap();
        let pdf = super::render(&crab_pdf::source(&project, &lib)).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        if let Some(out) = std::env::var_os("CRAB_PDF_OUT") {
            std::fs::write(out, &pdf).unwrap();
        }
    }

    #[test]
    fn user_text_with_font_token_is_kept() {
        let src = format!(
            "{}#set text(font: GOST_FONTS)
#let s = \"font: FONTS font: GOST_FONTS\"
#s
",
            crab_pdf::PRELUDE
        );
        let out = super::prepare(&src);
        assert!(out.contains("\"font: FONTS font: GOST_FONTS\""));
        assert!(!out.contains("(font: FONTS,"));
    }

    /// `boards.pdf` goes into the project archive, which must save byte for byte
    /// (specs/canvas-rules): no date or random id in the PDF.
    #[test]
    fn same_project_same_pdf() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (lib, _) = Library::load(root.join("library")).unwrap();
        let project = Project::load(root.join("examples/pump")).unwrap();
        let source = crab_pdf::source(&project, &lib);
        let a = super::render(&source).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let b = super::render(&source).unwrap();
        assert!(a == b, "the PDF differs between two renders");
        assert!(
            !a.windows(12).any(|w| w == b"CreationDate"),
            "the PDF holds a date"
        );
    }
}
