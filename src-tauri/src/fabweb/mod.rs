//! Fab store access through fab.com's own website, from a hidden fab.com page.
//! Unofficial: fab.com has no public API for this (the app says so before first use).
pub mod page;

/// A fab.com answer as the page saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct FabResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FabError {
    #[error("Signed out of fab.com.")]
    SignedOut,
    #[error("fab.com asked to confirm you're human.")]
    Challenge,
    #[error("fab.com is limiting requests; try again later.")]
    Throttled,
    #[error("fab.com didn't answer in time.")]
    Timeout,
    #[error("Not an allowed fab.com address: {0}")]
    NotAllowed(String),
    #[error("{0}")]
    Other(String),
}
