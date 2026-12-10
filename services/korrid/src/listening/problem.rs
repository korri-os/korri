//! A failed source read and the problem the person can act on.
pub use korri_surface_treaty::SurfaceListeningProblem as Problem;

/// Why a source gave nothing. A surface says either as "the source did not
/// answer" (ADR 0113 build: failures are `SourceUnreachable`).
#[derive(Clone, Debug, PartialEq)]
pub enum SourceError {
    Unreachable,
    CredentialMissing,
    CredentialUnauthorized,
    /// The plugin threw, or gave an output korrid refuses. The text is for
    /// the log only.
    Failed(String),
}

impl From<SourceError> for Problem {
    fn from(e: SourceError) -> Self {
        match e {
            SourceError::CredentialMissing => Self::CredentialMissing,
            SourceError::CredentialUnauthorized => Self::CredentialUnauthorized,
            _ => Self::SourceUnreachable,
        }
    }
}

