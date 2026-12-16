//! Tauri shell: exposes alg-core to the UI as commands and progress events.
//! The logic lives in `alg_core::job`; this layer holds the app state, opens
//! save dialogs and writes files (the webview gets no file-system access).
//! See DESIGN.md, "Implementation, the app shell".

mod commands;
mod log;
mod pdf;
mod settings;
mod state;

use tauri::Manager;

pub use commands::{AircraftInfo, DbInfo};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let config = app.path().app_config_dir()?;
            let logs = app.path().app_log_dir()?;
            app.manage(state::AppState::open(config.join("settings.json"), logs)?);
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                settings::prune_at_start(handle.clone()).await;
                commands::load_aircraft_db(handle).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::core_version,
            commands::app_info,
            commands::list_zones,
            commands::aircraft_db_status,
            commands::retry_aircraft_db,
            commands::open_log_folder,
            commands::open_about_link,
            commands::resolve_aircraft,
            commands::check_window,
            commands::import_windows,
            commands::generate,
            commands::forget_row,
            commands::save_archive,
            commands::report_model,
            commands::save_html,
            commands::save_pdf,
            settings::settings_view,
            settings::set_retention,
            settings::choose_cache_dir,
            settings::reset_cache_dir,
            settings::clear_cache,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the ALG application");
}
