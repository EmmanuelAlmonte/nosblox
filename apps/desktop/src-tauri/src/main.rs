#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod admit;
mod bridge;
mod diag;
mod draft_manifest;
mod ingame;
mod lifecycle;
#[cfg(all(debug_assertions, feature = "live-playtest"))]
mod playtest;
mod ports;
mod presence;
mod safe_launch;
mod signal;
mod social;
mod spawn;
mod storage;
mod storage_command;
mod terminate;
mod text_scale;
mod zap;
use tauri::Manager;

// The CLI bridge honours `NOSBLOX_DATA_DIR` only in a debug build (bridge.rs, ports.rs),
// so a release lab build would put the CLI's data in the real nosblox folder.
#[cfg(all(feature = "zap-lab", not(debug_assertions)))]
compile_error!("The regtest lab build (feature zap-lab) is a debug build only: it must never be built for release.");

fn main() {
    // The panic hook before anything else: a panic then writes one `app.panic` record
    // into desktop.jsonl once diagnostics started (nosblox-diag `install_panic_hook`).
    nosblox_diag::install_panic_hook();
    // Diagnostics first: records written before the sink starts are dropped.
    diag::start();
    let exiting = std::sync::atomic::AtomicBool::new(false);
    let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let builder = tauri::Builder::default();
    let safe_appearance = safe_launch::requested(std::env::args_os());
    let builder = if safe_appearance {
        builder.append_invoke_initialization_script(safe_launch::BOOT_MARKER)
    } else {
        builder
    };
    // The Windows folder picker (ports.rs `pick_folder_windows`); no page permission.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    // SL1 rule 3: the default macOS menu with the app's own Quit item (Cmd+Q). Other
    // platforms keep no menu bar; their close button is the only way to end the app.
    #[cfg(target_os = "macos")]
    let builder = builder.menu(lifecycle::menu).on_menu_event(|app, event| {
        if event.id() == lifecycle::QUIT_ITEM {
            lifecycle::decide(app, lifecycle::Trigger::Quit);
        }
    });
    builder
        .manage(social::SocialHub::from_env())
        .manage(ports::PortRuntime::default())
        .setup(move |app| {
            if safe_appearance {
                // New windows use default zoom; make it explicit for this process.
                let window = app
                    .get_webview_window(lifecycle::MAIN_WINDOW)
                    .ok_or_else(|| {
                        std::io::Error::other("Safe launch needs the main launcher window")
                    })?;
                window.set_zoom(1.0)?;
            }
            app.state::<std::sync::Arc<social::SocialHub>>()
                .set_app(app.handle().clone());
            // SL4 rule 2: a look whose session facts changed tells every page at once.
            let handle = app.handle().clone();
            app.state::<ports::PortRuntime>().set_on_change(move || {
                use tauri::Emitter;
                let _ = handle.emit(ports::SESSION_CHANGED, ());
            });
            // SL1 rule 5: look for a running session now, before any page asks.
            lifecycle::start(app.handle());
            #[cfg(all(debug_assertions, feature = "live-playtest"))]
            playtest::start(app.handle().clone());
            // SL1: the Dock's own Quit (any `terminate:`) asks like Cmd+Q (terminate.rs).
            #[cfg(target_os = "macos")]
            terminate::install(app.handle());
            Ok(())
        })
        // SL1 rule 2: the close button never closes the window at once; the decision
        // (hide, minimize or exit) is taken off the UI thread.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == lifecycle::MAIN_WINDOW {
                    api.prevent_close();
                    lifecycle::decide(window.app_handle(), lifecycle::Trigger::Close);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            text_scale::text_scale_set,
            bridge::games_detect,
            bridge::catalog_list,
            bridge::catalog_show,
            bridge::package_get,
            bridge::package_open_release_page,
            bridge::components_list,
            bridge::component_import_any,
            bridge::components_scan,
            bridge::component_open_page,
            bridge::install_plan,
            bridge::fetch,
            bridge::install,
            bridge::launch,
            bridge::uninstall,
            bridge::status,
            storage_command::storage_breakdown,
            draft_manifest::draft_manifest_check,
            bridge::updates_list,
            bridge::repair,
            bridge::verify,
            ports::port_status,
            ports::port_verify_built_runtime,
            ports::port_folders_get,
            ports::port_folder_set,
            ports::port_folder_pick,
            ports::port_prepare,
            ports::port_launch,
            ports::port_stop,
            ports::port_assets_import,
            ports::port_host,
            ports::internet::port_host_internet,
            ports::internet::port_internet_host_available,
            ports::internet::port_join_internet,
            ports::port_join,
            ports::port_switch,
            ports::port_remove,
            ports::release_plan,
            ports::release_setup,
            ports::release_approve,
            ports::release_remove,
            social::identity_get,
            social::identity_create,
            social::identity_connect_remote,
            social::signer_open_auth_url,
            social::identity_import,
            social::identity_import_encrypted,
            social::identity_watch,
            social::identity_export_backup,
            social::identity_remove,
            social::social_get,
            social::social_sync,
            social::social_follow,
            social::social_unfollow,
            social::social_profile_update,
            social::social_relays_set,
            presence::presence_get,
            presence::presence_set,
            signal::invites_get,
            signal::invites_sync,
            signal::signal_reset_clock_floor,
            signal::invite_send,
            signal::invite_respond,
            signal::invite_send_session,
            signal::invite_revoke,
            signal::invite_mark_joined,
            signal::connect_candidates,
            signal::connect_probe,
            zap::zap_open,
            zap::zap_resolve,
            zap::zap_review,
            zap::zap_prepare,
            zap::zap_open_wallet,
            zap::zap_status,
            zap::zap_close,
            zap::zap_history,
            zap::zap_network,
            lifecycle::app_stop_and_quit,
            diag::diag_ui
        ])
        .build(tauri::generate_context!())
        .expect("nosblox could not open its window")
        .run(move |app, event| {
            // SL1: a click on the Dock icon shows the hidden window again.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                lifecycle::show_main(app);
            }
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !finished.load(std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_exit();
                }
                if !exiting.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let app = app.clone();
                    let hub = app
                        .state::<std::sync::Arc<social::SocialHub>>()
                        .inner()
                        .clone();
                    // Keep the event loop free until the bounded last-status attempt ends.
                    let finished = finished.clone();
                    hub.shutdown_for_exit(move || {
                        finished.store(true, std::sync::atomic::Ordering::SeqCst);
                        diag::exit(0);
                        terminate::allow_exit();
                        app.exit(0);
                    });
                }
            }
        });
}
