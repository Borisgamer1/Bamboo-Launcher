//! Die Versionsliste für die Instanz-Dialoge.
//!
//! Der Kern lädt das Mojang-Manifest ohnehin für jede Installation, mit
//! Sechs-Stunden-Cache und zwei Hosts. Die Oberfläche fragt deshalb ihn statt
//! selbst zu laden: so kommt die Liste auch offline (Cache), hinter einem
//! Proxy und in WebViews an, deren eigenes HTTP blockiert ist.

use bamboo_launcher::config;
use bamboo_launcher::install::Installer;
use serde_json::{json, Value};

/// Das Mojang-Versionsmanifest als `[{ id, type, releaseTime }]`.
///
/// `null` heißt: weder Netz noch Cache. Die Oberfläche fällt dann auf ihren
/// eigenen Abruf zurück.
#[tauri::command]
pub async fn versions_manifest() -> Value {
    let installer = Installer::new(config::default_cache_dir());
    let Ok(versions) = installer.version_manifest(false).await else {
        return Value::Null;
    };
    Value::Array(
        versions
            .into_iter()
            .map(|entry| {
                json!({
                    "id": entry.id,
                    "type": entry.kind,
                    "releaseTime": entry.release_time,
                })
            })
            .collect(),
    )
}
