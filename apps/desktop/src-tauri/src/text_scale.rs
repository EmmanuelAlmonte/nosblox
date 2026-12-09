#[tauri::command]
pub(crate) fn text_scale_set(window: tauri::WebviewWindow, percent: u16) -> Result<(), String> {
    if !matches!(percent, 100 | 115 | 130) {
        return Err("TEXT_SCALE_INVALID: Choose one of the listed text sizes.".into());
    }
    window
        .set_zoom(f64::from(percent) / 100.0)
        .map_err(|_| "TEXT_SCALE_UNAVAILABLE: Could not change text size.".into())
}
