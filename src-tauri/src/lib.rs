//! Grimoire Launcher – Einstiegspunkt der Tauri-Anwendung.

mod archive;
mod auth;
mod catalog;
mod commands;
mod diskspace;
mod downloads;
mod fsutil;
mod game_session;
mod github;
mod install;
mod integrity;
mod model;
mod netguard;
mod process;
mod server_source;
mod settings;
mod store;
mod timeutil;
mod trust;
mod tracker;
mod version;
#[cfg(desktop)]
mod tray;

use std::{collections::HashMap, sync::Arc};

use commands::{AppState, SharedState};
use tauri::{Emitter, Manager};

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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Selbstupdate: prüft signierte Updates aus den GitHub-Releases.
            #[cfg(desktop)]
            {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_process::init())?;
                // Autostart: Beim Systemstart mit `--autostart` landet der Launcher unauffällig im Tray.
                app.handle().plugin(tauri_plugin_autostart::init(
                    tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                    Some(vec!["--autostart"]),
                ))?;
                tray::setup(app.handle())?;
                if std::env::args().any(|arg| arg == "--autostart") {
                    tray::hide_main_window(app.handle());
                }
            }

            let data_dir = app.path().app_data_dir()?;
            app.manage(settings::SettingsState(std::sync::Mutex::new(settings::SettingsStore::open(&data_dir))));
            let store = store::Store::open(&data_dir)
                .map_err(|err| format!("Bibliothek konnte nicht geladen werden ({}): {err}", data_dir.display()))?;
            eprintln!("[launcher] Datenverzeichnis: {}", data_dir.display());

            // Unterbrochene Installationen (Absturz/Stromausfall) zurückrollen und Staging-Reste löschen.
            {
                let mut roots = vec![store.games_dir.clone()];
                if let Some(custom) = app.state::<settings::SettingsState>().get().install_dir {
                    roots.push(custom.into());
                }
                for game in &store.library.games {
                    if let Some(parent) = game.install.as_ref().and_then(|i| i.dir.as_deref()).and_then(|d| std::path::Path::new(d).parent()) {
                        roots.push(parent.to_path_buf());
                    }
                }
                roots.sort();
                roots.dedup();
                for root in roots {
                    install::recover_interrupted(&root);
                }
            }

            let state: SharedState = Arc::new(std::sync::Mutex::new(AppState {
                store,
                tracker: Tracker::new(),
                children: HashMap::new(),
            }));

            // Download-Verwaltung: gespeicherte Liste laden (pausiert), Limit aus den Einstellungen übernehmen.
            let downloads = {
                let st = commands::lock(&state);
                downloads::DownloadManager::open(&data_dir, |id| st.store.game(id).is_some(), install::partial_progress)
            };
            downloads.set_limit_kbps(app.state::<settings::SettingsState>().get().download_limit_kbps);
            {
                let (run_app, run_state) = (app.handle().clone(), state.clone());
                let (changed_app, finished_app) = (app.handle().clone(), app.handle().clone());
                downloads.start(downloads::Backend {
                    run: Box::new(move |game_id, hooks| install::run_install(&run_app, &run_state, game_id, hooks)),
                    changed: Box::new(move |items| {
                        let _ = changed_app.emit(downloads::EVENT_DOWNLOADS_CHANGED, items);
                    }),
                    finished: Box::new(move |result| {
                        let _ = finished_app.emit(install::EVENT_INSTALL_FINISHED, result);
                    }),
                });
            }
            app.manage(downloads::DownloadsState(downloads));
            // „Dateien prüfen“: höchstens eine Prüfung gleichzeitig.
            app.manage(integrity::VerifyState(Arc::new(integrity::VerifyManager::default())));

            // Nach einem Launcher-Neustart: Läuft das zuletzt gestartete Spiel noch,
            // wird die Messung fortgesetzt; sonst wird die Sitzung abgeschlossen.
            {
                let mut st = commands::lock(&state);
                let persisted = st.store.library.running.clone();
                let AppState { tracker, children, .. } = &mut *st;
                let outcome = tracker.restore(persisted, timeutil::now_ms(), |pid, start| commands::is_alive(children, pid, start));
                drop(st);
                commands::handle_outcome(app.handle(), &state, outcome);
            }

            // Offline-Gedächtnis für Spielstarts (ohne Geheimnisse, siehe game_session.rs).
            app.manage(game_session::GameSessionState(Arc::new(game_session::OfflineMemory::open(&data_dir))));

            // Kontoanmeldung: Token liegen im Anmeldedatenspeicher des Betriebssystems, nie in der Weboberfläche.
            let auth_client = auth::AuthClient::new(&auth::base_url())?;
            app.manage(commands::AuthState(Arc::new(auth::AuthService::new(Box::new(auth::KeyringVault), auth_client))));

            app.manage(state.clone());
            commands::start_tracker_thread(app.handle().clone(), state);
            Ok(())
        })
        .on_window_event(|window, event| {
            // „Beim Schließen in den Tray“: Fenster verstecken statt den Launcher zu beenden.
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
                && window.state::<settings::SettingsState>().get().close_to_tray
            {
                api.prevent_close();
                let _ = window.hide();
            }
            #[cfg(not(desktop))]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            commands::auth_status,
            commands::auth_login,
            commands::auth_cancel_login,
            commands::auth_logout,
            commands::get_settings,
            commands::set_settings,
            commands::get_autostart,
            commands::set_autostart,
            commands::list_games,
            commands::get_tracking,
            commands::add_game,
            commands::update_game,
            commands::remove_game,
            commands::launch_game,
            commands::stop_game,
            commands::uninstall_game,
            commands::get_install_size,
            commands::verify_game,
            commands::cancel_verify,
            commands::repair_game,
            commands::import_cover,
            commands::import_cover_from_url,
            commands::get_catalog,
            commands::open_game_folder,
            commands::fetch_latest_release,
            commands::fetch_release_notes,
            commands::set_auto_update,
            commands::install_game,
            commands::get_downloads,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::prioritize_download,
            commands::get_install_space,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
