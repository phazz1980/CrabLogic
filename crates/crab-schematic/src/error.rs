/// Why the documentation could not be made.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Pdf(#[from] crab_pdf::PdfError),
    /// The panel has errors: a drawing of it could be wrong (cross-references to the wrong sheet).
    #[error("в щите есть ошибки, документация не собрана: {0}")]
    Panel(String),
}
