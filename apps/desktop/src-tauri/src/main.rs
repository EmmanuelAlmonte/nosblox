#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod admit;
mod bridge;
mod spawn;
fn main() {
    tauri::Builder::default()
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
            bridge::verify
        ])
        .run(tauri::generate_context!())
        .expect("nosblox could not open its window");
}
