use crate::error::{LauncherError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MIN_MEMORY_MB: u32 = 512;
pub const MAX_MEMORY_MB: u32 = 65_536;

/// RAM-Zuweisung, die 1:1 zu `-Xms` / `-Xmx` wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySettings {
    pub min_mb: u32,
    pub max_mb: u32,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            min_mb: 1024,
            max_mb: 4096,
        }
    }
}

impl MemorySettings {
    pub fn new(min_mb: u32, max_mb: u32) -> Self {
        Self { min_mb, max_mb }
    }

    /// Prüft die Grenzen und dass der Initial-Heap nicht über dem Maximum liegt.
    pub fn validate(&self) -> Result<()> {
        if self.max_mb < MIN_MEMORY_MB {
            return Err(LauncherError::InvalidSettings(format!(
                "Der maximale Heap muss mindestens {MIN_MEMORY_MB} MB betragen."
            )));
        }
        if self.max_mb > MAX_MEMORY_MB {
            return Err(LauncherError::InvalidSettings(format!(
                "Der maximale Heap darf höchstens {MAX_MEMORY_MB} MB betragen."
            )));
        }
        if self.min_mb > self.max_mb {
            return Err(LauncherError::InvalidSettings(
                "Der Initial-Heap (-Xms) darf nicht größer als der maximale Heap (-Xmx) sein."
                    .to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

/// Benutzereinstellungen, die als JSON neben dem Launcher liegen.
///
/// Dieselbe Datei kann die Electron-Shell geschrieben haben; ihre Feldnamen
/// sind camelCase (`curseForgeApiKey`). Die Aliase sorgen dafür, dass der
/// Rust-Kern deren Werte liest, statt sie als „keine Einstellungen“ zu
/// verwerfen.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherSettings {
    #[serde(default = "default_game_root", alias = "gameRoot")]
    pub game_root: PathBuf,
    #[serde(default, alias = "javaPath")]
    pub java_path: Option<PathBuf>,
    /// Optionaler CurseForge-API-Key aus älteren Fassungen. Gültig ist der
    /// mitgelieferte Key; nur `BAMBOO_CURSEFORGE_API_KEY` sticht ihn.
    #[serde(default, alias = "curseForgeApiKey", alias = "curseforgeApiKey")]
    pub curseforge_api_key: Option<String>,
    #[serde(default)]
    pub memory: MemorySettings,
    #[serde(default, alias = "extraJvmArgs")]
    pub extra_jvm_args: Vec<String>,
    #[serde(default, alias = "extraGameArgs")]
    pub extra_game_args: Vec<String>,
    #[serde(default, deserialize_with = "lenient_resolution")]
    pub resolution: Option<Resolution>,
    #[serde(default, alias = "demoMode")]
    pub demo_mode: bool,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            game_root: default_game_root(),
            java_path: None,
            curseforge_api_key: None,
            memory: MemorySettings::default(),
            extra_jvm_args: Vec::new(),
            extra_game_args: Vec::new(),
            resolution: None,
            demo_mode: false,
        }
    }
}

/// Eine fremde Datei darf ihre Auflösung anders ablegen; ein unbekanntes
/// Format soll dann nur dieses Feld kosten, nicht alle Einstellungen.
fn lenient_resolution<'de, D>(deserializer: D) -> std::result::Result<Option<Resolution>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

impl LauncherSettings {
    /// Lädt die Einstellungen oder liefert die Defaults, wenn noch keine Datei existiert.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        let settings: Self = serde_json::from_str(&text)?;
        settings.memory.validate()?;
        Ok(settings)
    }

    /// Schreibt die Einstellungen atomar über eine temporäre Datei.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.memory.validate()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, path)?;
        Ok(())
    }
}

/// `<APPDATA>\.minecraft` unter Windows, `~/.minecraft` sonst.
pub fn default_game_root() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join(".minecraft");
        }
    }
    home_dir().join(".minecraft")
}

/// Verzeichnis für Launcher-eigene Dateien (Einstellungen, Logs).
pub fn default_config_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("BambooLauncher");
        }
    }
    home_dir().join(".config").join("bamboo-launcher")
}

pub fn default_settings_path() -> PathBuf {
    default_config_dir().join("settings.json")
}

/// Mitgelieferte CurseForge-API-Keys, eine Zeile pro Key.
///
/// Die Keys werden beim Bauen in die Binary eingebettet, damit jeder Nutzer
/// CurseForge ohne eigene Einrichtung verwenden kann. Die Datei ist bewusst
/// versioniert: ein Build aus einem frischen Clone oder aus CI muss dieselben
/// Keys enthalten wie ein lokaler Build. Mehrere Keys sind kein Zufall: die
/// API kann einen Key für einzelne Endpunkte sperren, und der Client wechselt
/// dann auf den nächsten.
const BUNDLED_CURSEFORGE_API_KEYS: &str = include_str!("../resources/curseforge-key.txt");

/// Alle eingebetteten Keys in der Reihenfolge der Datei.
///
/// Getrimmt und ohne versehentliche Anfuehrungszeichen: ein per Copy-and-paste
/// gesetzter Key darf an Whitespace oder `"…"` nicht scheitern. Leere Zeilen
/// und `#`-Kommentare werden übersprungen.
pub fn bundled_curseforge_api_keys() -> Vec<String> {
    BUNDLED_CURSEFORGE_API_KEYS
        .lines()
        .map(str::trim)
        .map(|line| {
            line.trim_matches(|ch| ch == '"' || ch == '\'' || ch == '\u{feff}')
                .trim()
        })
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Der erste eingebettete Key, oder `None`, wenn die Datei leer ist.
pub fn bundled_curseforge_api_key() -> Option<String> {
    bundled_curseforge_api_keys().into_iter().next()
}

/// Einstellungsordner der alten Electron-Fassung.
///
/// Electron legte seinen `userData`-Ordner unter dem Paketnamen
/// `bamboo-launcher` an, der Rust-Kern nutzt `BambooLauncher`. Unter Windows
/// sind das wegen des Bindestrichs zwei verschiedene Ordner; ohne diesen Pfad
/// gingen Einstellungen wie der CurseForge-Key beim Wechsel verloren.
pub fn legacy_electron_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA")?;
        return Some(PathBuf::from(appdata).join("bamboo-launcher"));
    }
    if cfg!(target_os = "macos") {
        return Some(
            home_dir()
                .join("Library")
                .join("Application Support")
                .join("bamboo-launcher"),
        );
    }
    Some(home_dir().join(".config").join("bamboo-launcher"))
}

/// CurseForge-Key aus `settings.json` der alten Electron-Fassung.
///
/// Die Datei gehört nicht dem Kern; deshalb wird nur der Key gelesen und
/// nicht die ganze Datei als [`LauncherSettings`] übernommen (die übrigen
/// Felder haben dort ein anderes Format).
pub fn legacy_curseforge_api_key() -> Option<String> {
    let path = legacy_electron_config_dir()?.join("settings.json");
    legacy_curseforge_api_key_at(&path)
}

fn legacy_curseforge_api_key_at(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let settings: serde_json::Value = serde_json::from_str(&text).ok()?;
    let key = settings.get("curseForgeApiKey")?.as_str()?.trim();
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

/// Eigene Einstellungen des Rust-Kerns.
///
/// Bewusst eine eigene Datei: `settings.json` gehört der React-Oberfläche. Ein
/// Schreiben dorthin würde Theme, Sprache, Onboarding und den CurseForge-Key
/// der Oberfläche löschen.
pub fn default_core_settings_path() -> PathBuf {
    default_config_dir().join("core.json")
}

/// Zwischenspeicher für Manifeste (Versionsliste, Java-Runtimes).
pub fn default_cache_dir() -> PathBuf {
    default_config_dir().join("cache")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Build ohne eingebetteten Key lässt alle CurseForge-Inhalte aus.
    /// Abgeschnitten oder mit Leerzeichen wird der Key von der API abgelehnt,
    /// deshalb prüft der Test auch die Form.
    #[test]
    fn build_ships_a_usable_curseforge_key() {
        let keys = bundled_curseforge_api_keys();
        assert!(
            !keys.is_empty(),
            "resources/curseforge-key.txt fehlt oder enthält nur Kommentare"
        );
        for key in &keys {
            assert!(key.len() >= 40, "Key wirkt abgeschnitten: {} Zeichen", key.len());
            assert!(
                !key.chars().any(char::is_whitespace),
                "Key enthält Leerzeichen oder Zeilenumbrüche"
            );
        }
        assert_eq!(bundled_curseforge_api_key().as_deref(), Some(keys[0].as_str()));
    }

    #[test]
    fn default_memory_is_valid() {
        assert!(MemorySettings::default().validate().is_ok());
    }

    #[test]
    fn rejects_inverted_heap() {
        assert!(MemorySettings::new(4096, 2048).validate().is_err());
    }

    #[test]
    fn rejects_tiny_heap() {
        assert!(MemorySettings::new(256, 256).validate().is_err());
    }

    #[test]
    fn round_trips_through_json() {
        let settings = LauncherSettings::default();
        let json = serde_json::to_string(&settings).unwrap();
        let parsed: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.memory, settings.memory);
        assert_eq!(parsed.game_root, settings.game_root);
    }

    /// Ein Upgrade von der Electron-Fassung darf den Key nicht verlieren:
    /// er liegt unter `<appdata>/bamboo-launcher/settings.json`.
    #[test]
    fn reads_the_curseforge_key_of_the_electron_shell() {
        let dir = std::env::temp_dir().join(format!(
            "bamboo-legacy-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{ "currentTheme": "bamboo", "curseForgeApiKey": "  key-123  " }"#,
        )
        .unwrap();
        assert_eq!(legacy_curseforge_api_key_at(&path).as_deref(), Some("key-123"));

        std::fs::write(&path, r#"{ "curseForgeApiKey": "   " }"#).unwrap();
        assert_eq!(legacy_curseforge_api_key_at(&path), None);
        assert_eq!(legacy_curseforge_api_key_at(&dir.join("fehlt.json")), None);

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `%APPDATA%/bamboo-launcher/settings.json` schreibt die Electron-Shell:
    /// camelCase, ohne Spielwurzel, mit fremden Schlüsseln daneben. Diese Datei
    /// muss lesbar bleiben, sonst startet der Rust-Kern ohne CurseForge-Key.
    #[test]
    fn reads_the_settings_shape_of_the_electron_shell() {
        let json = r#"{
            "currentTheme": "bamboo",
            "lang": "de",
            "telemetryEnabled": false,
            "onboarding": { "done": true },
            "preferences": { "instanceDefaults": { "ramMb": 8192 } },
            "curseForgeApiKey": "  key-123  ",
            "gameRoot": "C:/Games/.minecraft",
            "resolution": "1920x1080"
        }"#;
        let parsed: LauncherSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.curseforge_api_key.as_deref(), Some("  key-123  "));
        assert_eq!(parsed.game_root, PathBuf::from("C:/Games/.minecraft"));
        assert!(
            parsed.resolution.is_none(),
            "unbekanntes Format kostet nur das Feld"
        );
    }
}
