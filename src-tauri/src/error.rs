//! App-wide error type; Display texts are shown to the user.
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum AppError {
    #[error("Fab refused the manifest request (403). Try again later.")]
    ManifestBlocked,
    #[error("Manifest incomplete: {0} chunk links missing")]
    ManifestIncomplete(usize),
    #[error("Network error: {0}")]
    Network(String),
    #[error("Disk error: {0}")]
    Io(String),
    #[error("Hash mismatch: {0}")]
    HashMismatch(String),
    #[error("Cancelled")]
    Cancelled,
    #[error("Not logged in to Epic")]
    NotLoggedIn,
    /// The sign-in may well be fine, but Epic couldn't be asked. Never a reason to forget it.
    #[error(
        "Couldn't reach Epic to refresh your sign-in. Your sign-in is kept; try again in a moment."
    )]
    EpicUnavailable,
    #[error("{0}")]
    Other(String),
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}
