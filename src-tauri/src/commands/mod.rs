use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct HealthStatus {
    pub app: &'static str,
    pub version: &'static str,
    pub status: &'static str,
}

#[tauri::command]
pub fn health_check() -> HealthStatus {
    HealthStatus {
        app: "CtxBaton",
        version: env!("CARGO_PKG_VERSION"),
        status: "ready",
    }
}
