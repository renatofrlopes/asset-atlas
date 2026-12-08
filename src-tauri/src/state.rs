//! Shared application state managed by Tauri.
use crate::auth::{KeyringStore, SessionStore};
use crate::config::{Config, app_data_dir};
use std::path::PathBuf;

pub struct AppState {
    pub egs: tokio::sync::Mutex<egs_api::EpicGames>,
    pub config: std::sync::Mutex<Config>,
    pub data_dir: PathBuf,
    pub session: Box<dyn SessionStore>,
}

impl AppState {
    pub fn new() -> Self {
        let data_dir = app_data_dir();
        AppState {
            egs: tokio::sync::Mutex::new(egs_api::EpicGames::new()),
            config: std::sync::Mutex::new(Config::load(&data_dir)),
            data_dir,
            session: Box::new(KeyringStore),
        }
    }
}
