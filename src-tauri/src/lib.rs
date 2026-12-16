//! Grimoire Launcher – Einstiegspunkt der Tauri-Anwendung.

mod catalog;
mod commands;
mod github;
mod install;
mod model;
mod process;
mod store;
mod timeutil;
mod tracker;
#[cfg(desktop)]
mod tray;

use std::{collections::HashMap, sync::Arc};

use commands::{AppState, SharedState};
use tauri::Manager;

use crate::tracker::Tracker;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Nur eine Instanz: Ein zweiter Start bringt das laufende Fenster nach vorn.
    // Muss als erstes Plugin registriert werden.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        tray::show_main_window(app);
    }));
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Selbstupdate: prüft signierte Updates aus den GitHub-Releases.
            #[cfg(desktop)]
            {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_process::init())?;
                tray::setup(app.handle())?;
            }

            let data_dir = app.path().app_data_dir()?;
            let store = store::Store::open(&data_dir)
                .map_err(|err| format!("Bibliothek konnte nicht geladen werden ({}): {err}", data_dir.display()))?;
            eprintln!("[launcher] Datenverzeichnis: {}", data_dir.display());

            let state: SharedState = Arc::new(std::sync::Mutex::new(AppState {
                store,
                tracker: Tracker::new(),
                children: HashMap::new(),
                installing: std::collections::HashSet::new(),
            }));

            // Nach einem Launcher-Neustart: Läuft das zuletzt gestartete Spiel noch,
            // wird die Messung fortgesetzt; sonst wird die Sitzung abgeschlossen.
            {
                let mut st = commands::lock(&state);
                let persisted = st.store.library.running.clone();
                let AppState { tracker, children, .. } = &mut *st;
                let outcome = tracker.restore(persisted, timeutil::now_ms(), |pid| commands::is_alive(children, pid));
                drop(st);
                commands::handle_outcome(app.handle(), &state, outcome);
            }

            app.manage(state.clone());
            commands::start_tracker_thread(app.handle().clone(), state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_games,
            commands::get_tracking,
            commands::add_game,
            commands::update_game,
            commands::remove_game,
            commands::launch_game,
            commands::import_cover,
            commands::import_cover_from_url,
            commands::get_catalog,
            commands::open_game_folder,
            commands::fetch_latest_release,
            commands::install_game,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
