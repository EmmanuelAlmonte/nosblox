use crate::{diag, storage};
use serde_json::{Value, json};

const UNAVAILABLE: &str = "STORAGE_UNAVAILABLE: Could not read nosblox storage on this device.";

fn row(usage: storage::Usage) -> Value {
    json!({ "bytes": usage.bytes, "partial": usage.partial })
}

#[tauri::command]
pub(crate) async fn storage_breakdown() -> Result<Value, String> {
    let data = diag::data_dir_with(|name| std::env::var_os(name)).ok_or(UNAVAILABLE)?;
    tauri::async_runtime::spawn_blocking(move || {
        let totals = storage::measure(&data).ok_or_else(|| UNAVAILABLE.to_owned())?;
        Ok(json!({
            "builds": row(totals.builds),
            "archives": row(totals.archives),
            "logs": row(totals.logs),
        }))
    })
    .await
    .map_err(|_| UNAVAILABLE.to_owned())?
}
