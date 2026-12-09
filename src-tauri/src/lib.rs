pub mod auth;
pub mod config;
pub mod error;
pub mod library;
pub mod manifest;
pub mod index;
pub mod state;
pub mod vault;
pub mod verify;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        .invoke_handler(tauri::generate_handler![
            auth::auth_status,
            auth::submit_auth_code,
            auth::open_login_window,
            auth::logout,
            library::get_library,
            library::get_vault,
            library::set_vault,
            verify::verify_asset,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
