fn main() {
    // Tauri constructs IPC futures on the Windows UI thread before Tokio
    // owns them. Reserve enough address space there; commit stays at 4 KiB.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=nosblox-desktop=/STACK:4194304");
    }
    tauri_build::build();
}
