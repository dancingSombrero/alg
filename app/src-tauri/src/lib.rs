//! Tauri shell: exposes alg-core to the UI as commands and progress events.

/// Version of the Rust core library.
#[tauri::command]
fn core_version() -> &'static str {
    alg_core::VERSION
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![core_version])
        .run(tauri::generate_context!())
        .expect("error while running the ALG application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn core_version_matches_core() {
        assert_eq!(super::core_version(), alg_core::VERSION);
    }
}
