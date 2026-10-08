#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod admit;
mod bridge;
mod social;
mod spawn;
fn main() {
    tauri::Builder::default()
        .manage(social::SocialHub::from_env())
        .invoke_handler(tauri::generate_handler![
            bridge::games_detect,
            bridge::catalog_list,
            bridge::package_get,
            bridge::components_list,
            bridge::component_import_any,
            bridge::components_scan,
            bridge::component_open_page,
            bridge::install_plan,
            bridge::install,
            bridge::launch,
            bridge::uninstall,
            bridge::status,
            bridge::repair,
            bridge::verify,
            social::identity_get,
            social::identity_create,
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
            social::social_relays_set
        ])
        .run(tauri::generate_context!())
        .expect("nosblox could not open its window");
}
