#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // No commands, plugins, game access, wallets, or network clients.
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("nosblox could not open its mock window");
}
