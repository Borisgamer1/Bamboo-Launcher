//! Tauri command layer for the ported renderer.
//!
//! Every command is the Rust end of the channel the Electron preload used to
//! expose, so the React UI keeps its exact markup and only changes transport.

use bamboo_launcher::auth::{self, MicrosoftAuth};
use bamboo_launcher::backup::{BackupManager, DEFAULT_KEEP};
use bamboo_launcher::config::{self, LauncherSettings, MemorySettings, Resolution};
use bamboo_launcher::cosmetics;
use bamboo_launcher::doctor;
use bamboo_launcher::download::{Downloader as FileDownloader, FileSpec};
use bamboo_launcher::error::LauncherError;
use bamboo_launcher::game_settings;
use bamboo_launcher::install::{self, InstallEvent, InstallOptions, Installer};
use bamboo_launcher::instances::{self, InstanceManager};
use bamboo_launcher::java;
use bamboo_launcher::launcher::{self, Account, LaunchEvent, LaunchOptions};
use bamboo_launcher::loader::{parse_loader_profile_id, LoaderInstaller};
use bamboo_launcher::modpack::ModpackImporter;
use bamboo_launcher::mods::{self, Loader};
use bamboo_launcher::sessions;
use bamboo_launcher::token_store::{self, ResilientStore, SessionManager};
use bamboo_launcher::version;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

/// Long-lived process bookkeeping: a game is addressed by its instance folder.
#[derive(Default)]
pub struct LauncherState {
    running: Mutex<HashMap<String, u32>>,
    auth_pending: AtomicBool,
    /// Signal für den laufenden Browser-Login; `auth_cancel` löst es aus.
    auth_cancel: Mutex<Option<std::sync::Arc<tokio::sync::Notify>>>,
    closing: AtomicBool,
}

impl LauncherState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    pub fn mark_closing(&self) {
        self.closing.store(true, Ordering::SeqCst);
    }

    /// Legt ein neues Abbruchsignal für den nächsten Login an.
    pub fn begin_auth_cancel(&self) -> std::sync::Arc<tokio::sync::Notify> {
        let notify = std::sync::Arc::new(tokio::sync::Notify::new());
        if let Ok(mut slot) = self.auth_cancel.lock() {
            *slot = Some(notify.clone());
        }
        notify
    }

    /// Weckt einen wartenden Login. `notify_one` merkt sich das Signal, falls
    /// der Klick vor dem Warten ankommt.
    pub fn cancel_auth(&self) -> bool {
        match self.auth_cancel.lock() {
            Ok(slot) => match slot.as_ref() {
                Some(notify) => {
                    notify.notify_one();
                    true
                }
                None => false,
            },
            Err(_) => false,
        }
    }

    pub fn clear_auth_cancel(&self) {
        if let Ok(mut slot) = self.auth_cancel.lock() {
            *slot = None;
        }
    }

    /// Läuft die Instanz gerade? Backups und Welt-Aktionen dürfen eine offene
    /// Instanz nicht unter den Füßen verändern.
    pub fn is_instance_running(&self, folder: &str) -> bool {
        self.running
            .lock()
            .map(|running| running.contains_key(folder))
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

pub(crate) fn ui_settings_path() -> PathBuf {
    config::default_config_dir().join("ui-settings.json")
}

/// Die Oberfläche speichert den Schalter oben in `ui-settings.json`; ältere
/// Stände hatten ihn unter `preferences`. Ohne Einstellung wird erfasst.
pub(crate) fn statistics_enabled() -> bool {
    read_json(&ui_settings_path())
        .and_then(|settings| {
            settings
                .get("statisticsEnabled")
                .or_else(|| settings.pointer("/preferences/statisticsEnabled"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(true)
}

fn profiles_path() -> PathBuf {
    config::default_config_dir().join("profiles.json")
}

/// Kern-Einstellungen aus `core.json`; solange die Datei fehlt, dienen die
/// Werte der Oberfläche als Startpunkt (gleiche Spielwurzel, gleicher Key).
pub(crate) fn load_rust_settings() -> LauncherSettings {
    let core = config::default_core_settings_path();
    if core.is_file() {
        if let Ok(settings) = LauncherSettings::load(&core) {
            return settings;
        }
    }
    LauncherSettings::load(&config::default_settings_path()).unwrap_or_default()
}

pub(crate) fn manager(root: &Path) -> InstanceManager {
    let mut extra = instances::legacy_profiles_roots(&config::default_config_dir());
    // Das Spielverzeichnis kann die alten `profiles/` selbst tragen – auch
    // wenn die Electron-Wurzeldatei fehlt oder auf einen anderen Ordner zeigt.
    let profiles = root.join("profiles");
    if profiles.is_dir() && !extra.iter().any(|known| known == &profiles) {
        extra.push(profiles);
    }
    InstanceManager::new(root.join("instances")).with_extra_roots(extra)
}

/// Wurzel für Versionen, Libraries und Assets zu einer Instanz. Verwaltete
/// Instanzen teilen sich den Spielordner, die alten Profile haben ihre eigene
/// Wurzel mit eigenem `versions`, `libraries` und `assets`.
pub(crate) fn instance_content_root(root: &Path, instance_dir: &Path, version_id: &str) -> PathBuf {
    let own = instances::content_root(instance_dir);
    if !version_id.is_empty() {
        if let Some(own) = &own {
            if own.join("versions").join(version_id).is_dir() {
                return own.clone();
            }
        }
        if root.join("versions").join(version_id).is_dir() {
            return root.to_path_buf();
        }
    }
    own.filter(|dir| dir.join("versions").is_dir())
        .unwrap_or_else(|| root.to_path_buf())
}

/// Eintrag der alten Instanzliste, falls die Instanz von dort stammt.
fn legacy_profile(folder: &str) -> Option<instances::LegacyProfile> {
    instances::legacy_profiles(&config::default_config_dir())
        .into_iter()
        .find(|profile| profile.folder.eq_ignore_ascii_case(folder.trim()))
}

/// Versions-ID der Instanz: aus `instance.json`, sonst aus der alten Liste.
pub(crate) fn instance_version_id(instance: &instances::Instance) -> Option<String> {
    instance
        .version_id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| legacy_profile(&instance.name).and_then(|profile| profile.version_id))
}

/// Anzeigename: alte Instanzliste, dann `instance.json`, zuletzt der Ordner.
fn instance_display_name(instance: &instances::Instance) -> String {
    legacy_profile(&instance.name)
        .map(|profile| profile.name)
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            read_json(&instance.dir.join("instance.json"))
                .and_then(|meta| meta.get("name").and_then(Value::as_str).map(str::to_string))
                .filter(|name| !name.trim().is_empty())
        })
        .unwrap_or_else(|| instance.name.clone())
}

/// Instanzordner für einen Ordnernamen – auch für Profile der Vorgänger-App.
///
/// Ein ungültiger Name wird abgelehnt, statt als Pfad unter `instances/`
/// weiterverwendet zu werden: `..\..` oder ein Laufwerksbuchstabe landeten
/// sonst außerhalb der Spielwurzel – beim Start, beim Download und beim
/// Löschen von Dateien.
fn instance_dir_or(root: &Path, folder: &str) -> Result<PathBuf, LauncherError> {
    manager(root).instance_dir(folder)
}

pub(crate) fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub(crate) fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text).map_err(|error| error.to_string())?;
    std::fs::rename(&temp, path).map_err(|error| error.to_string())
}

fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                merge(target.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (target, value) => *target = value.clone(),
    }
}

/// Der System-Speicher mit Rückfall auf den Arbeitsspeicher: scheitert das
/// Speichern, bleibt die Anmeldung trotzdem nutzbar und die Oberfläche warnt
/// über `tokenStoreDegraded`.
pub(crate) fn session_manager() -> SessionManager<ResilientStore> {
    SessionManager::new(ResilientStore::new())
}

fn auth_status_from(book: &token_store::AccountBook, pending: bool) -> Value {
    match book.active_account() {
        Some(session) => {
            let now = token_store::now_ms();
            json!({
                "signedIn": true,
                "pending": pending,
                "tokenStoreDegraded": token_store::storage_degraded(),
                "account": {
                    "id": session.uuid,
                    "name": session.username,
                    "uuid": session.uuid,
                    "type": "Microsoft",
                    "active": true,
                    "avatar": format!("https://mc-heads.net/avatar/{}/64", session.uuid),
                    "expiresAt": session.minecraft_expires_at,
                    "expired": !session.tokens_valid(now),
                    "hasRefreshToken": session.refresh_token().is_some(),
                }
            })
        }
        None => json!({
            "signedIn": false,
            "pending": pending,
            "tokenStoreDegraded": token_store::storage_degraded(),
            "account": null,
        }),
    }
}

fn current_auth_status(pending: bool) -> Value {
    let book = session_manager().load_book().unwrap_or_default();
    auth_status_from(&book, pending)
}

/// Ein Eintrag der Kontenliste (Ansicht der Oberfläche).
fn account_view(session: &token_store::StoredSession, active: Option<&str>) -> Value {
    json!({
        "id": session.uuid,
        "name": session.username,
        "uuid": session.uuid,
        "type": "microsoft",
        "active": active.is_some_and(|id| id.eq_ignore_ascii_case(&session.uuid)),
        "avatar": format!("https://mc-heads.net/avatar/{}/64", session.uuid),
        "hasToken": !session.minecraft_access_token.is_empty(),
    })
}

fn account_list(book: &token_store::AccountBook) -> Value {
    let active = book.active.as_deref();
    json!(book
        .accounts
        .iter()
        .map(|session| account_view(session, active))
        .collect::<Vec<_>>())
}

pub(crate) fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("explorer");
        command.arg(path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(path);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/pid", &pid.to_string(), "/f", "/t"])
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .spawn();
    }
}

fn safe_file_name(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err(format!("Ungültiger Dateiname: {name}"));
    }
    Ok(name)
}

/// Kanonischer Ordnername einer Inhaltsart. Die Oberfläche schickt je nach
/// Aufruf `mod`/`mods`, `shader`/`shaderpacks` usw.; Cache-Schlüssel und
/// Ordner müssen für jede Schreibweise derselbe sein.
fn content_kind(item_type: &str) -> &'static str {
    match item_type {
        "resourcepacks" | "resourcepack" => "resourcepacks",
        "shaderpacks" | "shaderpack" | "shader" | "shaders" => "shaderpacks",
        "datapacks" | "datapack" => "datapacks",
        "worlds" | "world" | "saves" => "saves",
        _ => "mods",
    }
}

fn content_dir(instance_dir: &Path, item_type: &str) -> PathBuf {
    instance_dir.join(content_kind(item_type))
}

/// Entfernt eine Datei samt ihrer deaktivierten Variante. Fehler werden
/// bewusst ignoriert: Ein neuer Download darf nie an einer alten Kopie scheitern.
fn remove_content_variants(dir: &Path, file_name: &str) {
    let bare = file_name.trim_end_matches(".disabled");
    for candidate in [
        file_name.to_string(),
        format!("{file_name}.disabled"),
        bare.to_string(),
        format!("{bare}.disabled"),
    ] {
        let _ = std::fs::remove_file(dir.join(candidate));
    }
}

fn loader_label(loader: Loader) -> String {
    loader.label().to_string()
}

/// Schreibweise, die die Oberfläche in `Instance["modloader"]` erwartet.
fn loader_slug(loader: Loader) -> String {
    match loader {
        Loader::Fabric => "Fabric",
        Loader::Forge => "Forge",
        // Die UI führt NeoForge als `Neoforge`; nur das Anzeige-Label trägt
        // die große Schreibweise. Vorher fiel der Filter dadurch leer aus.
        Loader::NeoForge => "Neoforge",
        Loader::Quilt => "Quilt",
    }
    .to_string()
}

/// Loader-Version aus der Profil-ID. Fabric und Quilt tragen sie vor der
/// Minecraft-Version (`fabric-loader-0.16.10-1.20.1`), Forge dahinter
/// (`1.20.1-forge-47.2.0`), NeoForge allein (`neoforge-21.1.77`).
///
/// Der letzte Bindestrich-Abschnitt taugt dafür nicht: bei Fabric ist das die
/// Minecraft-Version, nicht die Loader-Version.
fn loader_version_from_id(loader: Loader, version_id: &str) -> String {
    let id = version_id.trim();
    let version = match loader {
        Loader::Fabric => id
            .strip_prefix("fabric-loader-")
            .and_then(|rest| rest.rsplit_once('-').map(|(version, _)| version)),
        Loader::Quilt => id
            .strip_prefix("quilt-loader-")
            .and_then(|rest| rest.rsplit_once('-').map(|(version, _)| version)),
        Loader::Forge => id.split_once("-forge-").map(|(_, version)| version),
        Loader::NeoForge => id
            .strip_prefix("neoforge-")
            .or_else(|| id.split_once("-neoforge-").map(|(_, version)| version)),
    };
    version.unwrap_or_default().to_string()
}

/// Erstellungsdatum (Millisekunden) und gemerkte Ordnergröße einer Instanz.
///
/// Das Datum kommt aus `instance.json`; fehlt es (alte Profile), zählt der
/// Anlagezeitpunkt des Ordners. So steht bei Importen immer der Importtag da.
/// Erstellungsdatum in Millisekunden: aus `instance.json`, sonst der Ordner.
fn instance_created_at(meta: Option<&Value>, dir: &Path) -> u64 {
    let stored = meta
        .and_then(|meta| meta.get("created_at").or_else(|| meta.get("createdAt")))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    // Ältere Stände schrieben Sekunden, neue Millisekunden.
    let stored = if stored > 0 && stored < 10_000_000_000 {
        stored.saturating_mul(1000)
    } else {
        stored
    };
    if stored > 0 {
        return stored;
    }
    std::fs::metadata(dir)
        .and_then(|meta| meta.created())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

/// Zuletzt ermittelte Ordnergröße aus `instance.json`.
fn cached_instance_size(meta: Option<&Value>) -> Option<String> {
    meta.and_then(|meta| meta.get("size_label"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(crate) fn instance_profile(root: &Path, instance: &instances::Instance) -> Value {
    let settings = load_rust_settings();
    let display_name = instance_display_name(instance);
    let version_id = instance_version_id(instance);
    let content_root =
        instance_content_root(root, &instance.dir, version_id.as_deref().unwrap_or(""));
    let (minecraft, loader, loader_version) = match &version_id {
        Some(version_id) => {
            let resolved = version::resolve_version(&content_root, version_id).ok();
            let loader = mods::detect_instance_loader(&content_root, version_id);
            (
                resolved
                    .as_ref()
                    .map(|value| value.minecraft_version.clone())
                    .unwrap_or_else(|| version_id.clone()),
                loader,
                loader
                    .map(|loader| loader_version_from_id(loader, version_id))
                    .unwrap_or_default(),
            )
        }
        None => ("1.21".to_string(), None, String::new()),
    };

    // Was auf der Platte liegt, kennt der Core selbst: eine frisch importierte
    // Instanz zeigt ihre Dateien damit sofort, statt auf den Tab-Scan der
    // Oberfläche zu warten. Projekt-ID und Quelle kommen aus der Bestandsdatei,
    // damit Update-Prüfungen auch nach einem Pack-Update funktionieren.
    let ledger = mods::ModLedger::load(&instance.dir).ok();
    let (content, mod_count) = disk_content(&instance.dir, ledger.as_ref());
    // Die installierten Projekt-IDs stehen schon in der Inhaltsliste; sie aus
    // dem Ledger erneut zu lesen wäre eine zweite Wahrheit mit anderem Stand.
    let installed_mods: Vec<String> = content
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("mods"))
        .filter_map(|item| item.get("projectId").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let session_summary = sessions::summary(&instance.dir);
    // Die Bestandsdatei weiß, ob die Instanz aus einem Pack stammt – das ist
    // verlässlicher als ein von der Oberfläche gespeicherter Wert.
    let pack = ledger.as_ref().and_then(|ledger| {
        ledger
            .pack
            .clone()
            .map(|pack| (pack, ledger_source(ledger)))
    });

    // Erstellungsdatum und zuletzt ermittelte Ordnergröße stehen in der
    // Instanzdatei. Für importierte Instanzen ist das der Importtag, weil
    // `create` den Zeitpunkt beim Anlegen schreibt.
    let meta = read_json(&instance.dir.join("instance.json"));
    let created_at = instance_created_at(meta.as_ref(), &instance.dir);
    let cached_size = cached_instance_size(meta.as_ref());
    // Bild, Beschreibung und Speicher eines Imports stehen in der Instanzdatei.
    let stored_description = meta
        .as_ref()
        .and_then(|meta| meta.get("description").or_else(|| meta.get("desc")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string();
    let stored_thumbnail = meta
        .as_ref()
        .and_then(|meta| meta.get("thumbnail"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string();
    let stored_ram = meta
        .as_ref()
        .and_then(|meta| meta.get("ram"))
        .and_then(Value::as_u64);
    let play_time_ms = instances::playtime_ms(&instance.dir);
    let mut profile = json!({
        "id": instance.name,
        "name": display_name,
        "folderName": instance.name,
        "path": instance.dir.to_string_lossy(),
        "version": minecraft,
        "loader": loader.map(loader_slug).unwrap_or_else(|| "Vanilla".to_string()),
        "loaderVersion": loader_version,
        "minecraftVersion": minecraft,
        "lastPlayed": "Nie",
        "size": cached_size.unwrap_or_default(),
        "mods": mod_count,
        "desc": stored_description,
        "thumbnail": stored_thumbnail,
        "javaPath": "Automatisch",
        "installedMods": installed_mods,
        "content": content,
        "ram": stored_ram.unwrap_or(u64::from(settings.memory.max_mb)),
        "playTimeMs": play_time_ms,
        "createdAt": created_at,
        "sessionCount": session_summary.count,
        "lastPlayedAt": session_summary.last_seen,
        "isModpack": pack.is_some(),
    });

    if let Some(version_id) = &version_id {
        profile["versionId"] = json!(version_id);
    }
    if let Some(loader) = loader {
        profile["modLoader"] = json!(loader_label(loader));
    }
    if let Some((pack, source)) = &pack {
        profile["modpackVersion"] = json!(pack.version_id);
        if let Some(source) = source {
            profile["modpackSource"] = json!(source);
        }
    }
    profile
}

/// Woher die installierten Mods stammen, soweit die Bestandsdatei es weiß.
fn ledger_source(ledger: &mods::ModLedger) -> Option<&'static str> {
    if ledger
        .mods
        .iter()
        .any(|record| record.source == mods::ModSource::Modrinth)
    {
        Some("modrinth")
    } else if ledger
        .mods
        .iter()
        .any(|record| record.source == mods::ModSource::CurseForge)
    {
        Some("curseforge")
    } else {
        None
    }
}

/// Inhalte einer Instanz für die Oberfläche: Plattenstand plus Projekt-ID und
/// Quelle aus der Bestandsdatei. Damit antwortet ein Pack-Update gezielt mit
/// der neuen Liste, statt das ganze Profil neu zu projizieren.
pub(crate) fn instance_content(
    instance: &instances::Instance,
) -> (Vec<Value>, usize, Option<&'static str>) {
    let ledger = mods::ModLedger::load(&instance.dir).ok();
    let (content, mods) = disk_content(&instance.dir, ledger.as_ref());
    (content, mods, ledger.as_ref().and_then(ledger_source))
}

/// Dateien der vier Inhalts-Ordner, ohne Netz. Name und Version kommen aus der
/// Jar selbst, damit ein Forge-Mod nicht als Dateiname erscheint. Für Mods aus
/// der Bestandsdatei kommen Projekt-ID, Quelle und Versionsnummer dazu – ohne
/// sie würde die Inhaltsliste nach einem Pack-Update ihre Identität verlieren.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CachedModMeta {
    size: u64,
    modified: u64,
    #[serde(default)]
    metadata: Option<instances::ModMetadata>,
}

/// Größe und Änderungszeit mit einem einzigen `metadata`-Aufruf.
fn file_size_and_mtime(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default();
    (meta.len(), modified)
}

/// Metadaten einer Mod: aus dem Cache, sonst aus der JAR. Größe und
/// Änderungszeit entscheiden, ob der Eintrag noch gilt.
fn cached_mod_metadata(
    cache: &mut HashMap<String, CachedModMeta>,
    path: &Path,
    file_name: &str,
    size: u64,
    modified: u64,
    dirty: &mut bool,
) -> Option<instances::ModMetadata> {
    // `x.jar.disabled` und `x.jar` sind dieselbe Datei; ein Deaktivieren soll
    // sie nicht neu einlesen lassen.
    let key = file_name
        .strip_suffix(".disabled")
        .unwrap_or(file_name)
        .to_string();
    if let Some(entry) = cache.get(&key) {
        if entry.size == size && entry.modified == modified {
            return entry.metadata.clone();
        }
    }
    let metadata = instances::read_mod_metadata(path);
    cache.insert(
        key,
        CachedModMeta {
            size,
            modified,
            metadata: metadata.clone(),
        },
    );
    *dirty = true;
    metadata
}

fn disk_content(instance_dir: &Path, ledger: Option<&mods::ModLedger>) -> (Vec<Value>, usize) {
    let mut items = Vec::new();
    let mut mods = 0;
    // Name und Version stecken in der JAR. Das Auspacken ist der teuerste Teil
    // des Profil-Ladens, deshalb wird das Ergebnis je Datei (Größe + mtime)
    // zwischengespeichert; ein geänderter Mod wird neu gelesen.
    let cache_path = instance_dir.join("bamboo").join("mod-meta-cache.json");
    let mut cache: HashMap<String, CachedModMeta> = read_json(&cache_path)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    let mut cache_dirty = false;
    // Was Modrinth/CurseForge über eine Datei wissen (Titel, Icon, Slug,
    // Version), steht in `bamboo/identified.json`. Ohne diesen Blick zeigte
    // der Inhalt-Tab nach jedem Neustart wieder nur den JAR-Namen ohne Icon,
    // obwohl die Erkennung jeden Start erneut dieselben Daten geholt hat.
    let identities = mods::cache::IdentityCache::load(instance_dir);
    for item_type in ["mods", "resourcepacks", "shaderpacks", "datapacks"] {
        let dir = instance_dir.join(item_type);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().is_file())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        for file_name in names {
            let path = dir.join(&file_name);
            let (size, modified) = file_size_and_mtime(&path);
            let metadata = if item_type == "mods" {
                cached_mod_metadata(
                    &mut cache,
                    &path,
                    &file_name,
                    size,
                    modified,
                    &mut cache_dirty,
                )
            } else {
                None
            };
            let plain_name = file_name.strip_suffix(".disabled").unwrap_or(&file_name);
            // Eine Erkennung kann unter dem deaktivierten Namen oder dem
            // Basisnamen abgelegt sein; beide Varianten gehören zur Datei.
            let matched = [file_name.as_str(), plain_name].iter().find_map(|name| {
                identities.get_fuzzy(&format!("{item_type}/{name}"), size, modified)
            });
            let identified = matched.map(|(identified, _)| identified);
            // Ein Treffer nur über die Größe kann zu ersetztem Inhalt gehören.
            // Name und Icon bleiben stehen, Projekt und Slug nicht: die
            // Erkennung läuft dann einmal und schreibt den frischen Stempel.
            let exact = matched.map(|(_, exact)| exact).unwrap_or(true);
            let stem = file_name
                .trim_end_matches(".disabled")
                .trim_end_matches(".jar")
                .trim_end_matches(".zip")
                .to_string();
            let name = identified
                .map(|entry| entry.name.trim())
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    metadata
                        .as_ref()
                        .and_then(|meta| meta.name.clone().or_else(|| meta.id.clone()))
                })
                .unwrap_or(stem);
            let mod_id = metadata.as_ref().and_then(|meta| meta.id.clone());
            let record = if item_type == "mods" {
                ledger.and_then(|ledger| {
                    ledger
                        .mods
                        .iter()
                        .find(|record| record.file_name == plain_name)
                })
            } else {
                None
            };
            let version_number = record
                .map(|record| record.version_number.clone())
                // Alte Bestände trugen den Dateinamen als Version ein. Die
                // erkannte Version ist dann die richtige Anzeige, sonst stünde
                // für immer `sodium-0.6.9.jar` als Version in der Liste.
                .filter(|value| {
                    let value = value.trim();
                    !value.is_empty() && value != plain_name
                })
                .or_else(|| {
                    identified
                        .map(|entry| entry.version_number.trim().to_string())
                        .filter(|value| !value.is_empty())
                })
                .or_else(|| metadata.as_ref().and_then(|meta| meta.version.clone()))
                .unwrap_or_default();
            if item_type == "mods" {
                mods += 1;
            }
            let mut item = json!({
                "id": format!("disk:{item_type}:{file_name}"),
                "name": name,
                "fileName": file_name,
                "version": "",
                "versionNumber": version_number,
                "type": item_type,
                "enabled": !file_name.ends_with(".disabled"),
                "locked": false,
            });
            if let Some(mod_id) = mod_id {
                item["modId"] = json!(mod_id);
            }
            if let Some(identified) = identified {
                if exact && !identified.slug.trim().is_empty() {
                    item["slug"] = json!(identified.slug);
                }
                if !identified.icon_url.trim().is_empty() {
                    item["iconUrl"] = json!(identified.icon_url);
                }
            }
            if let Some(record) = record {
                item["projectId"] = json!(record.project_id);
                item["source"] = json!(match record.source {
                    mods::ModSource::Modrinth => "modrinth",
                    mods::ModSource::CurseForge => "curseforge",
                });
            } else if let Some(identified) = identified {
                if exact && !identified.project_id.trim().is_empty() {
                    item["projectId"] = json!(identified.project_id);
                }
                if exact {
                    if let Some(source) = mods::ModSource::parse(&identified.source) {
                        item["source"] = json!(source.slug());
                    }
                }
            }
            items.push(item);
        }
    }
    if cache_dirty {
        if let Ok(value) = serde_json::to_value(&cache) {
            let _ = write_json(&cache_path, &value);
        }
    }
    (items, mods)
}

/// Stored profiles first, then instances that exist on disk but were never
/// written to `profiles.json` (a fresh import, a CLI-created instance).
fn merged_profiles(root: &Path) -> Vec<Value> {
    let mut profiles: Vec<Value> = read_json(&profiles_path())
        .or_else(|| read_json(&config::default_config_dir().join("profiles.json")))
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();

    let known: Vec<String> = profiles
        .iter()
        .filter_map(|profile| {
            profile
                .get("folderName")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();

    if let Ok(instances) = manager(root).list() {
        for instance in instances {
            let fresh = instance_profile(root, &instance);
            match known
                .iter()
                .position(|folder| folder.eq_ignore_ascii_case(&instance.name))
            {
                // The stored profile keeps cover, description and playtime;
                // version, loader and path come from the disk truth. Content
                // is disk truth too: keeping an old in-memory list here made
                // updated jars appear twice and kept slug-only project ids
                // alive after a restart.
                Some(index) => {
                    let mut merged = profiles[index].clone();
                    for key in [
                        "version",
                        "minecraftVersion",
                        "loader",
                        "loaderVersion",
                        "versionId",
                        "modLoader",
                        "path",
                        "folderName",
                        "isModpack",
                        "content",
                        "mods",
                        "installedMods",
                        "modpackVersion",
                        "modpackSource",
                        "size",
                        "createdAt",
                        "playTimeMs",
                        // Sessions gehören dem Kern, nicht dem zuletzt von der
                        // Oberfläche gespeicherten Stand.
                        "sessionCount",
                        "lastPlayedAt",
                    ] {
                        if let Some(value) = fresh.get(key) {
                            merged[key] = value.clone();
                        }
                    }
                    profiles[index] = merged;
                }
                None => profiles.push(fresh),
            }
        }
    }
    profiles
}

/// Lädt eine Version samt Client-JAR, Libraries, Assets und Java nach.
async fn install_version_with_progress<F>(
    root: &Path,
    version_id: &str,
    on_event: F,
) -> std::result::Result<(), String>
where
    F: Fn(InstallEvent) + Send + Sync + 'static,
{
    Installer::new(config::default_cache_dir())
        .install_version(root, version_id, &InstallOptions::default(), on_event)
        .await
        .map(|_| ())
        .map_err(|error| {
            format!("Minecraft {version_id} ließ sich nicht automatisch installieren: {error}")
        })
}

/// Lädt die Basisversion nach, wenn sie fehlt oder unvollständig ist.
///
/// Eine neue Instanz darf nicht daran scheitern, dass Minecraft noch nicht
/// installiert ist: der Launcher holt Version, Client-Jar, Libraries, Assets und
/// bei Bedarf Java selbst. Der Fortschritt läuft über
/// `instance-install-progress`.
async fn ensure_installed_version(
    app: &AppHandle,
    root: &Path,
    version_id: &str,
    folder: &str,
) -> std::result::Result<(), String> {
    // Geprüft wird die ganze Version, nicht nur das Client-JAR: eine halbe
    // Installation würde sonst erst im Loader oder im Classpath scheitern.
    if install::version_is_complete(root, version_id) {
        return Ok(());
    }

    let progress_app = app.clone();
    let progress_folder = folder.to_string();
    install_version_with_progress(root, version_id, move |event: InstallEvent| {
        let percent = if event.progress.total == 0 {
            0
        } else {
            (event.progress.completed * 100 / event.progress.total) as u32
        };
        // Bewusst kein `launch-progress`: der Startzustand der Oberfläche hängt
        // an diesem Event und würde für eine noch unfertige Instanz hängen
        // bleiben. Hier läuft nur die Installation einer Version.
        let _ = progress_app.emit(
            "instance-install-progress",
            json!({
                "folderName": progress_folder,
                "percent": percent,
                "label": event.step.label(),
            }),
        );
    })
    .await
}

/// Lädt eine fehlende oder unvollständige Basisversion vor dem Start nach.
///
/// Geprüft wird die aufgelöste Kette aus Basisversion und Loader-Profil: die
/// `<version>.json`, die `<version>.jar` und jede Library samt Native-Archiv.
/// Fehlt etwas, läuft die vollständige Installation vor dem Start und der
/// Fortschritt erscheint im normalen Startbalken.
///
/// Alte Profile bringen ihre eigene Version mit; dort bleibt es beim Fehler,
/// statt in einen fremden Spielordner zu schreiben.
async fn ensure_version_for_launch(
    app: &AppHandle,
    content_root: &Path,
    root: &Path,
    version_id: &str,
    folder: &str,
    started: u64,
) -> std::result::Result<(), String> {
    // Vollständig plus SHA-1 von Client-JAR, Natives und Asset-Index: genau die
    // Dateien, die ein Start liest. Alle Libraries zu hashen wäre bei jedem
    // Start zu teuer, das macht die Reparatur.
    if install::version_is_verified(content_root, version_id).await {
        return Ok(());
    }
    if content_root != root {
        return Err(format!(
            "Version '{version_id}' ist in diesem alten Profil unvollständig. Repariere die Instanz, um die Dateien neu zu laden."
        ));
    }

    let progress_app = app.clone();
    let progress_folder = folder.to_string();
    let version = version_id.to_string();
    install_version_with_progress(root, version_id, move |event: InstallEvent| {
        let percent = if event.progress.total == 0 {
            0
        } else {
            (event.progress.completed * 100 / event.progress.total) as u32
        };
        // Der Start wartet auf diesen Schritt; die Oberfläche zeigt ihn im
        // normalen Startbalken (10–50 %), der danach weiterläuft.
        emit_progress(
            &progress_app,
            &progress_folder,
            &progress_folder,
            10 + percent * 40 / 100,
            &format!(
                "Minecraft {version} wird installiert: {}",
                event.step.label()
            ),
            started,
        );
    })
    .await
}

/// Erzeugt ein fehlendes Loader-Profil aus den Angaben des Starts neu.
///
/// Der normale Installer kennt nur Vanilla-Versionen aus dem Mojang-Manifest.
/// Ein gelöschtes oder zerstörtes Fabric-/Forge-Profil würde den Start sonst
/// mit „nicht installiert“ beenden. Der Start-Payload nennt Loader und
/// Minecraft-Version; fehlt die feste Loader-Version, wird sie aus der
/// bisherigen Profil-ID übernommen, damit die Instanz auf ihrem Profil bleibt.
async fn ensure_loader_profile(
    app: &AppHandle,
    root: &Path,
    content_root: &Path,
    version_id: &mut String,
    folder: &str,
    payload: &Value,
    started: u64,
) -> std::result::Result<(), String> {
    // Auch ein unlesbares Profil zählt als fehlend: Sonst würde der Start an
    // einem halb geschriebenen JSON scheitern, statt es neu zu erzeugen.
    let readable = std::fs::read(version::version_json_path(content_root, version_id))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<version::VersionJson>(&bytes).ok())
        .is_some();
    if readable {
        return Ok(());
    }
    let Some(loader) = payload
        .get("modLoader")
        .and_then(Value::as_str)
        .and_then(Loader::parse)
    else {
        return Ok(());
    };
    // In den Profilordner eines alten Profils wird nicht geschrieben.
    if content_root != root {
        return Ok(());
    }
    let minecraft = payload
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!("Das Profil '{version_id}' fehlt und die Minecraft-Version ist unbekannt.")
        })?;

    let pinned = payload
        .get("loaderVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            parse_loader_profile_id(version_id, minecraft).map(|profile| profile.loader_version)
        });

    emit_progress(
        app,
        folder,
        folder,
        8,
        &format!("{} {minecraft} wird vorbereitet", loader.label()),
        started,
    );
    let installed = LoaderInstaller::new(config::default_cache_dir())
        .install(root, minecraft, loader, pinned.as_deref())
        .await
        .map_err(|error| {
            format!("Das Loader-Profil '{version_id}' ließ sich nicht neu erzeugen: {error}")
        })?;

    if installed.version_id != *version_id {
        // Ohne feste Loader-Version kann ein neueres Profil entstanden sein;
        // die Instanz wird mitgezogen, damit der nächste Start dasselbe nutzt.
        if !folder.is_empty() {
            manager(root)
                .set_version(folder, &installed.version_id)
                .map_err(|error| error.to_string())?;
        }
        *version_id = installed.version_id;
    }
    Ok(())
}

fn emit_progress(
    app: &AppHandle,
    folder: &str,
    name: &str,
    percent: u32,
    label: &str,
    started: u64,
) {
    let _ = app.emit(
        "launch-progress",
        json!({
            "folderName": folder,
            "profileName": name,
            "percent": percent,
            "label": label,
            "startedAt": started,
        }),
    );
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_settings() -> Value {
    let mut settings = read_json(&ui_settings_path()).unwrap_or_else(|| json!({}));
    let rust = load_rust_settings();
    settings["gameRoot"] = json!(rust.game_root.to_string_lossy());
    // Der Key bleibt im Kern: die Oberfläche erfährt nur, ob einer gesetzt ist,
    // und schickt beim Speichern einen neuen Wert. So landet das Geheimnis
    // nicht unnötig im Renderer.
    let key_set = curseforge_api_key().is_some();
    if let Some(object) = settings.as_object_mut() {
        object.remove("curseForgeApiKey");
    }
    settings["curseForgeApiKeySet"] = json!(key_set);
    settings
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Value) -> bool {
    let mut stored = read_json(&ui_settings_path()).unwrap_or_else(|| json!({}));
    merge(&mut stored, &settings);
    if write_json(&ui_settings_path(), &stored).is_err() {
        return false;
    }

    // The renderer owns the preferences; mirror the fields the core launches
    // with so CLI and UI stay on the same page.
    if let Some(defaults) = stored
        .get("preferences")
        .and_then(|preferences| preferences.get("instanceDefaults"))
    {
        let mut rust = load_rust_settings();
        let max = defaults
            .get("ramMb")
            .and_then(Value::as_u64)
            .unwrap_or(rust.memory.max_mb as u64)
            .clamp(config::MIN_MEMORY_MB as u64, config::MAX_MEMORY_MB as u64)
            as u32;
        let min = defaults
            .get("minRamMb")
            .and_then(Value::as_u64)
            .unwrap_or(rust.memory.min_mb as u64)
            .min(max as u64) as u32;
        rust.memory = MemorySettings::new(min, max);
        if let Some(java) = defaults.get("javaPath").and_then(Value::as_str) {
            rust.java_path = if java.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(java))
            };
        }
        // Nie in `settings.json` schreiben: die Datei gehört der Oberfläche.
        let _ = rust.save(&config::default_core_settings_path());
    }

    // Die Auswahl im Cosmetics-Tab wirkt sofort: Pakete wandern in die
    // eingeschlossenen Instanzen und verlassen die ausgeschlossenen.
    sync_cosmetics_into_instances(&load_rust_settings().game_root);

    let _ = app.emit("settings-saved", json!(true));
    true
}

// ---------------------------------------------------------------------------
// Instances and profiles
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_profiles() -> Value {
    Value::Array(merged_profiles(&load_rust_settings().game_root))
}

#[tauri::command]
pub fn save_profiles(profiles: Vec<Value>) -> bool {
    write_json(&profiles_path(), &Value::Array(profiles)).is_ok()
}

#[tauri::command]
pub fn list_instances() -> Value {
    let root = load_rust_settings().game_root;
    let settings = load_rust_settings();
    let listed = manager(&root).list().unwrap_or_default();
    let records: Vec<Value> = listed
        .iter()
        .map(|instance| {
            let version_id = instance_version_id(instance).unwrap_or_default();
            let content_root = instance_content_root(&root, &instance.dir, &version_id);
            let resolved = version::resolve_version(&content_root, &version_id).ok();
            let loader = mods::detect_instance_loader(&content_root, &version_id);
            json!({
                "id": instance.name,
                "name": instance_display_name(instance),
                "folderName": instance.name,
                "path": instance.dir.to_string_lossy(),
                "legacy": content_root != root,
                "version": version_id,
                "loader": loader.map(loader_label).unwrap_or_else(|| "vanilla".to_string()),
                "loaderVersion": loader
                    .map(|loader| loader_version_from_id(loader, &version_id))
                    .unwrap_or_default(),
                "javaPath": settings.java_path.as_ref().map(|path| path.to_string_lossy().to_string()).unwrap_or_default(),
                "minMemory": settings.memory.min_mb,
                "maxMemory": settings.memory.max_mb,
                "minecraftVersion": resolved.map(|value| value.minecraft_version).unwrap_or_default(),
                "createdAt": 0,
                "updatedAt": 0,
            })
        })
        .collect();
    Value::Array(records)
}

/// Legt die Instanz im geprüften Ordner an; ein abweichender Anzeigename
/// landet in `instance.json`.
///
/// Vorher entstand der Ordner aus dem ungeprüften Anzeigenamen: eine zweite
/// Instanz mit gleichem Namen scheiterte an „existiert bereits“, obwohl die
/// Oberfläche einen freien Ordnernamen (`survival-2`) mitgeschickt hatte, und
/// Zeichen wie `:` oder `\` umgingen die Namensprüfung ganz.
fn create_instance_in(
    manager: &InstanceManager,
    folder: &str,
    name: &str,
    version_id: &str,
) -> Result<instances::Instance, LauncherError> {
    let instance = manager.create(folder, Some(version_id))?;
    if !name.trim().is_empty() && name.trim() != folder.trim() {
        let meta_path = instance.dir.join("instance.json");
        if let Some(mut meta) = read_json(&meta_path) {
            meta["name"] = json!(name.trim());
            let _ = write_json(&meta_path, &meta);
        }
    }
    Ok(instance)
}

#[tauri::command]
pub async fn create_instance(app: AppHandle, data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data
        .get("folderName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let name = data
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&folder)
        .trim()
        .to_string();
    let base_version = data
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("1.21")
        .to_string();

    if let Err(error) = instances::validate_instance_name(&folder) {
        return json!({"success": false, "error": error.to_string(), "code": "invalid-name"});
    }

    let manager = manager(&root);
    if manager
        .instance_dir(&folder)
        .map(|dir| dir.exists())
        .unwrap_or(false)
    {
        return json!({"success": false, "error": format!("'{folder}' existiert bereits."), "code": "exists"});
    }

    // Ohne installierte Basisversion kann weder ein Loader-Profil entstehen
    // noch die Instanz starten. Der Launcher lädt sie deshalb beim Anlegen mit.
    if let Err(error) = ensure_installed_version(&app, &root, &base_version, &folder).await {
        return json!({"success": false, "code": "install-failed", "error": error});
    }

    // A loader instance needs its launch profile; when that fails the instance
    // is still created on the base version so the user can repair it later.
    let mut version_id = base_version.clone();
    let loader = data
        .get("loader")
        .and_then(Value::as_str)
        .and_then(Loader::parse)
        .or_else(|| {
            data.get("modLoader")
                .and_then(Value::as_str)
                .and_then(Loader::parse)
        });
    if let Some(loader) = loader {
        let pinned = data
            .get("loaderVersion")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let installer = LoaderInstaller::new(config::default_cache_dir());
        // A failed loader install must not look like a successful creation:
        // the user would get a vanilla instance they never asked for.
        match installer
            .install(&root, &base_version, loader, pinned)
            .await
        {
            Ok(installed) => version_id = installed.version_id,
            Err(error) => {
                return json!({
                    "success": false,
                    "code": "loader-unsupported",
                    "error": format!("{} ließ sich nicht installieren: {error}", loader.label()),
                })
            }
        }
    }

    match create_instance_in(&manager, &folder, &name, &version_id) {
        Ok(instance) => {
            // Eine neue Instanz startet mit den installierten Cosmetics, sofern
            // sie nicht auf der Ausschlussliste steht.
            sync_cosmetics_into_instances(&root);
            json!({
                "success": true,
                "folderName": instance.name,
                "name": name,
                "path": instance.dir.to_string_lossy(),
                "created": true,
                "keybindCount": 0,
            })
        }
        Err(error) => {
            json!({"success": false, "error": error.to_string(), "code": "create-failed"})
        }
    }
}

#[tauri::command]
pub fn rename_instance(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let old = data
        .get("oldFolderName")
        .and_then(Value::as_str)
        .unwrap_or("");
    let new = data
        .get("newName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let manager = manager(&root);

    let Ok(source) = manager.instance_dir(old) else {
        return json!({"success": false, "error": "Ungültiger Instanzname.", "code": "invalid-name"});
    };
    if instances::validate_instance_name(new).is_err() {
        return json!({"success": false, "error": "Ungültiger Instanzname.", "code": "invalid-name"});
    }
    if !source.is_dir() {
        return json!({"success": false, "error": format!("'{old}' wurde nicht gefunden."), "code": "not-found"});
    }
    // Die umbenannte Instanz bleibt in ihrem Ordner: fremde Profile werden
    // nicht in den verwalteten Spielordner verschoben.
    let target = source
        .parent()
        .map(|parent| parent.join(new))
        .unwrap_or_else(|| manager.instance_dir(new).unwrap_or_else(|_| source.clone()));
    if target.exists() {
        return json!({"success": false, "error": format!("'{new}' existiert bereits."), "code": "exists"});
    }
    if let Err(error) = std::fs::rename(&source, &target) {
        return json!({"success": false, "error": error.to_string(), "code": "rename-failed"});
    }
    if let Some(mut meta) = read_json(&target.join("instance.json")) {
        meta["name"] = json!(new);
        let _ = write_json(&target.join("instance.json"), &meta);
    }
    json!({"success": true, "newFolderName": new})
}

#[tauri::command]
pub fn delete_instance_files(folder_name: String, state: State<'_, LauncherState>) -> Value {
    let folder = folder_name.trim();
    // Offene Spieldateien sperren das Löschen nur teilweise: remove_dir_all
    // würde Welten und Configs mitnehmen und einen Rest zurücklassen.
    if state.is_instance_running(folder) {
        return json!({
            "success": false,
            "code": "running",
            "error": "Die Instanz läuft. Beende das Spiel, bevor du sie löschst."
        });
    }
    let root = load_rust_settings().game_root;
    match manager(&root).remove(folder) {
        Ok(()) => json!({"success": true, "deleted": true}),
        Err(error) => {
            json!({"success": false, "error": error.to_string(), "code": "delete-failed"})
        }
    }
}

#[tauri::command]
pub fn open_instance_folder(folder_name: String) -> Value {
    let root = load_rust_settings().game_root;
    match manager(&root).instance_dir(&folder_name) {
        Ok(dir) if dir.is_dir() => match open_path(&dir) {
            Ok(()) => json!({"success": true}),
            Err(error) => json!({"success": false, "error": error}),
        },
        Ok(_) => json!({"success": false, "error": "Instanz nicht gefunden."}),
        Err(error) => json!({"success": false, "error": error.to_string()}),
    }
}

#[tauri::command]
pub async fn change_instance_version(data: Value, app: AppHandle) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let mc_version = data.get("mcVersion").and_then(Value::as_str).unwrap_or("");
    // Ein laufendes Spiel hält seine Version und Welten offen; der Wechsel
    // würde ihm die Basis unter den Füßen wegziehen.
    let running = app
        .try_state::<LauncherState>()
        .is_some_and(|state| state.is_instance_running(folder));
    if running {
        return json!({
            "success": false,
            "code": "running",
            "error": "Die Instanz läuft. Beende das Spiel, bevor du die Version wechselst."
        });
    }
    let loader = data
        .get("loader")
        .and_then(Value::as_str)
        .and_then(Loader::parse);

    // Auch ein Versionswechsel braucht die Basis. Fehlt sie, wird sie geladen,
    // statt den Wechsel mit „nicht installiert“ abzulehnen.
    if let Err(error) = ensure_installed_version(&app, &root, mc_version, folder).await {
        return json!({"success": false, "code": "install-failed", "error": error});
    }

    let mut version_id = mc_version.to_string();
    if let Some(loader) = loader {
        let pinned = data
            .get("loaderVersion")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        match LoaderInstaller::new(config::default_cache_dir())
            .install(&root, mc_version, loader, pinned)
            .await
        {
            Ok(installed) => version_id = installed.version_id,
            Err(error) => {
                return json!({"success": false, "error": error.to_string(), "code": "loader-failed"})
            }
        }
    }

    let manager = manager(&root);
    let Ok(instance) = manager.load(folder) else {
        return json!({"success": false, "error": "Instanz nicht gefunden.", "code": "not-found"});
    };
    // Ein Versionswechsel ändert die Basis unter Welten und Configs. Die
    // Sicherung entsteht erst, wenn der Loader wirklich installiert ist.
    let backup = match BackupManager::new(&instance.dir).create("Vor Versionswechsel", DEFAULT_KEEP)
    {
        Ok(entry) => entry,
        Err(error) => {
            return json!({
                "success": false,
                "error": format!("Sicherung fehlgeschlagen: {error}"),
                "code": "backup-failed"
            })
        }
    };

    match manager.set_version(folder, &version_id) {
        Ok(_) => json!({
            "success": true,
            "mcVersion": mc_version,
            "loader": loader.map(loader_label).unwrap_or_else(|| "vanilla".to_string()),
            "loaderVersion": data.get("loaderVersion").cloned().unwrap_or(Value::Null),
            "versionId": version_id,
            "backup": backup,
        }),
        Err(error) => {
            json!({"success": false, "error": error.to_string(), "code": "version-failed"})
        }
    }
}

#[tauri::command]
pub fn update_launch_settings(folder_name: String, patch: Value) -> Value {
    let mut profiles = merged_profiles(&load_rust_settings().game_root);
    let mut updated = Value::Null;
    for profile in profiles.iter_mut() {
        let matches = profile
            .get("folderName")
            .and_then(Value::as_str)
            .map(|folder| folder.eq_ignore_ascii_case(&folder_name))
            .unwrap_or(false);
        if matches {
            merge(profile, &patch);
            updated = profile.clone();
        }
    }
    let _ = write_json(&profiles_path(), &Value::Array(profiles));
    updated
}

#[tauri::command]
pub fn read_latest_log(folder_name: String) -> String {
    let root = load_rust_settings().game_root;
    let Ok(instance_dir) = instance_dir_or(&root, &folder_name) else {
        return String::new();
    };
    let path = instance_dir.join("logs").join("latest.log");
    std::fs::read_to_string(path).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Accounts
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn auth_status(state: State<'_, LauncherState>) -> Value {
    current_auth_status(state.auth_pending.load(Ordering::Relaxed))
}

#[tauri::command]
pub async fn auth_login(app: AppHandle, state: State<'_, LauncherState>) -> Result<Value, String> {
    if state.auth_pending.swap(true, Ordering::SeqCst) {
        return Ok(current_auth_status(true));
    }
    let cancel = state.begin_auth_cancel();
    let _ = app.emit("bamboo:auth:changed", current_auth_status(true));

    let outcome = match MicrosoftAuth::new()
        .login_with_cancel(auth::open_browser, &cancel)
        .await
    {
        // Ein belegter Port (etwa von einem alten Versuch) darf die Anmeldung
        // nicht verhindern: Microsoft behandelt Loopback-Ports als austauschbar.
        Err(auth::AuthError::PortBusy(_)) => {
            let mut config = auth::AuthConfig::default();
            config.port = 0;
            MicrosoftAuth::with_config(config)
                .login_with_cancel(auth::open_browser, &cancel)
                .await
        }
        other => other,
    };
    state.auth_pending.store(false, Ordering::SeqCst);
    state.clear_auth_cancel();

    match outcome {
        Ok(outcome) => {
            // Ein vorhandenes Konto wird ersetzt, ein neues kommt dazu und wird
            // aktiv. Ein stiller Speicherfehler hätte wie ein kaputter Login
            // ausgesehen, deshalb geht er an die Oberfläche zurück.
            if let Err(error) = session_manager().save(&outcome) {
                let status = current_auth_status(false);
                let _ = app.emit("bamboo:auth:changed", status);
                return Err(format!(
                    "Die Sitzung konnte nicht gespeichert werden: {error}"
                ));
            }
            let status = current_auth_status(false);
            let _ = app.emit("bamboo:auth:changed", status.clone());
            Ok(status)
        }
        Err(error) => {
            let status = current_auth_status(false);
            let _ = app.emit("bamboo:auth:changed", status.clone());
            Err(error.to_string())
        }
    }
}

#[tauri::command]
pub fn auth_cancel(state: State<'_, LauncherState>) -> bool {
    state.cancel_auth()
}

#[tauri::command]
pub fn auth_logout(app: AppHandle, account_id: Option<String>) -> Value {
    let manager = session_manager();
    let book = manager.load_book().unwrap_or_default();
    let target = account_id
        .filter(|id| !id.trim().is_empty())
        .or_else(|| book.active.clone());
    // Ein Abmelden, das die Sitzung nicht wirklich entfernt, muss als Fehler
    // ankommen: Sonst zeigte die Oberfläche „abgemeldet“, während der nächste
    // Start den Nutzer wieder anmeldet.
    let mut failure: Option<String> = None;
    let book = match target {
        Some(id) => match manager.remove_account(&id) {
            Ok(book) => book,
            Err(error) => {
                failure = Some(error.to_string());
                book
            }
        },
        None => match manager.clear() {
            Ok(()) => token_store::AccountBook::default(),
            Err(error) => {
                failure = Some(error.to_string());
                book
            }
        },
    };
    let mut status = auth_status_from(&book, false);
    if let Some(error) = failure {
        status["error"] = json!(error);
    }
    let _ = app.emit("bamboo:auth:changed", status.clone());
    status
}

#[tauri::command]
pub async fn auth_refresh(app: AppHandle, account_id: Option<String>) -> Value {
    let manager = session_manager();
    let book = manager.load_book().unwrap_or_default();
    let target = account_id
        .filter(|id| !id.trim().is_empty())
        .or_else(|| book.active.clone());
    if let Some(session) = target
        .as_deref()
        .and_then(|id| {
            book.accounts
                .iter()
                .find(|account| account.uuid.eq_ignore_ascii_case(id))
        })
        .cloned()
    {
        if let Some(refresh_token) = session.refresh_token().map(str::to_string) {
            match MicrosoftAuth::new().refresh(&refresh_token).await {
                Ok(outcome) => {
                    let _ = manager.replace_account(&outcome);
                }
                // Abgelaufen heißt hier wirklich: neu anmelden.
                Err(auth::AuthError::InvalidGrant) => {
                    let _ = manager.remove_account(&session.uuid);
                }
                Err(_) => {}
            }
        }
    }
    let status = current_auth_status(false);
    let _ = app.emit("bamboo:auth:changed", status.clone());
    status
}

#[tauri::command]
pub fn player_identity() -> Value {
    let book = session_manager().load_book().unwrap_or_default();
    match book.active_account() {
        Some(session) => json!({
            "uuid": session.uuid,
            "username": session.username,
            "type": "Microsoft",
        }),
        None => Value::Null,
    }
}

#[tauri::command]
pub fn list_accounts() -> Value {
    let book = session_manager().load_book().unwrap_or_default();
    account_list(&book)
}

#[tauri::command]
pub fn set_active_account(app: AppHandle, id: String) -> Value {
    let manager = session_manager();
    let book = manager.set_active(&id).unwrap_or_default();
    let status = auth_status_from(&book, false);
    let _ = app.emit("bamboo:auth:changed", status);
    account_list(&book)
}

#[tauri::command]
pub fn remove_account(app: AppHandle, id: String) -> Value {
    let manager = session_manager();
    let book = manager.remove_account(&id).unwrap_or_default();
    let status = auth_status_from(&book, false);
    let _ = app.emit("bamboo:auth:changed", status);
    account_list(&book)
}

// ---------------------------------------------------------------------------
// Launch
// ---------------------------------------------------------------------------

/// Erneuert die Sitzung, wenn das Minecraft-Token kurz vor dem Ablauf steht.
///
/// Ohne das startete das Spiel mit einem abgelaufenen Token und die Anmeldung
/// scheiterte erst mitten im Start.
async fn refresh_session_if_stale() {
    let manager = session_manager();
    let Ok(Some(session)) = manager.load() else {
        return;
    };
    let expires = session.minecraft_expires_at;
    // Zehn Minuten Vorlauf: ein laufender Start darf nicht dazwischen geraten.
    if expires > 0 && expires.saturating_sub(token_store::now_ms()) > 10 * 60 * 1000 {
        return;
    }
    let Some(refresh_token) = session.refresh_token().map(str::to_string) else {
        return;
    };
    if let Ok(outcome) = MicrosoftAuth::new().refresh(&refresh_token).await {
        let _ = manager.replace_account(&outcome);
    }
}

#[tauri::command]
pub async fn launch_game(
    app: AppHandle,
    state: State<'_, LauncherState>,
    payload: Value,
) -> Result<(), String> {
    let folder = payload
        .get("folderName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let profile = payload
        .get("profileName")
        .and_then(Value::as_str)
        .unwrap_or("Bamboo")
        .to_string();
    let started = token_store::now_ms();
    let root = load_rust_settings().game_root;
    // Ohne Ordnernamen startet das Spiel im Spielverzeichnis selbst; so war es
    // schon vor der Namensprüfung. Ein roher Pfad aus dem Payload darf dagegen
    // nie zur Spielwurzel werden.
    let instance_dir = if folder.trim().is_empty() {
        root.join("instances")
    } else {
        match instance_dir_or(&root, &folder) {
            Ok(dir) => dir,
            Err(error) => {
                let _ = app.emit(
                    "launch-failed",
                    json!({
                        "folderName": folder.clone(),
                        "profileName": profile.clone(),
                        "message": error.to_string(),
                        "code": "invalid-folder",
                    }),
                );
                return Ok(());
            }
        }
    };
    let track_session = statistics_enabled();

    // Dieselbe Instanz nicht zweimal starten; verschiedene Instanzen dürfen
    // parallel laufen, dafür gibt es keine Obergrenze.
    if let Ok(running) = state.running.lock() {
        if running.contains_key(&folder) {
            let _ = app.emit(
                "launch-failed",
                json!({
                    "folderName": folder.clone(),
                    "profileName": profile.clone(),
                    "message": "Diese Instanz läuft bereits.",
                    "code": "already-running",
                }),
            );
            return Ok(());
        }
    }

    // Ein abgelaufenes Minecraft-Token würde den Start mit einer Anmeldung
    // quittieren; vorher still erneuern, mit Obergrenze, damit ein hängender
    // Microsoft-Server den Start nicht blockiert.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        refresh_session_if_stale(),
    )
    .await;

    emit_progress(
        &app,
        &folder,
        &profile,
        8,
        "Start wird vorbereitet",
        started,
    );

    match prepare_and_spawn(&app, &payload, &folder, started).await {
        Ok((mut process, options_pending)) => {
            if let Some(pid) = process.pid() {
                if let Ok(mut running) = state.running.lock() {
                    running.insert(folder.clone(), pid);
                }
            }
            // Erst jetzt: Das Spiel läuft, die Panel-Werte gehören ihm.
            if let Some(dir) = options_pending {
                let _ = launcher::mark_options_applied(&dir);
            }
            if track_session {
                let _ = sessions::record_start(&instance_dir);
            }
            emit_progress(&app, &folder, &profile, 65, "Spiel startet", started);

            let app_handle = app.clone();
            let folder_key = folder.clone();
            let profile_name = profile.clone();
            let session_dir = instance_dir.clone();
            tauri::async_runtime::spawn(async move {
                let status = process
                    .pump_until_exit(|event| match event {
                        LaunchEvent::Ready => {
                            let _ = app_handle.emit("launch-ready", &profile_name);
                        }
                        LaunchEvent::CrashReport(path) => {
                            let _ = app_handle
                                .emit("launch-status", format!("Crash-Report: {}", path.display()));
                        }
                        LaunchEvent::Line { .. } => {}
                    })
                    .await;

                let code = status
                    .map(|status| status.code().unwrap_or(0))
                    .unwrap_or(-1);
                if track_session {
                    let _ = sessions::record_end(&session_dir);
                }
                // Nach dem Ende wieder freigeben, sonst hält der Kern die
                // Instanz für immer als laufend und verweigert den nächsten Start.
                if let Some(state) = app_handle.try_state::<LauncherState>() {
                    if let Ok(mut running) = state.running.lock() {
                        running.remove(&folder_key);
                    }
                }
                let _ = app_handle.emit(
                    "game-closed",
                    json!({
                        "code": code,
                        "profileName": profile_name,
                        "folderName": folder_key,
                    }),
                );
            });
            Ok(())
        }
        Err(message) => {
            let _ = app.emit(
                "launch-failed",
                json!({
                    "folderName": folder,
                    "profileName": profile,
                    "message": message,
                    "code": "launch-failed",
                }),
            );
            Ok(())
        }
    }
}

/// Startet das Spiel und meldet zurück, in welchem Ordner die Panel-Optionen
/// noch als „nicht übernommen“ markiert werden müssen (siehe
/// `launcher::mark_options_applied`).
async fn prepare_and_spawn(
    app: &AppHandle,
    payload: &Value,
    folder: &str,
    started: u64,
) -> Result<(launcher::GameProcess, Option<PathBuf>), String> {
    let settings = load_rust_settings();
    let root = settings.game_root.clone();
    // Ein Start ist der sicherste Moment für den Abgleich: auch Instanzen, die
    // vor dem letzten Install angelegt wurden, sehen die Pakete.
    sync_cosmetics_into_instances(&root);
    let instance = if folder.is_empty() {
        None
    } else {
        manager(&root).load(folder).ok()
    };
    let (working_dir, log_path) = match &instance {
        Some(instance) => (
            instance.dir.clone(),
            Some(instance.dir.join("logs").join("latest.log")),
        ),
        None => (root.clone(), None),
    };

    // Ein Resourcepack im Ordner ist im Spiel nur sichtbar, wenn die
    // options.txt es auswählt. Der Start ist der Moment, in dem die Datei dem
    // Spiel gehört – vorher nachtragen, was noch fehlt. Ein Fehler darf den
    // Start nicht verhindern.
    let _ = launcher::apply_resource_packs(&working_dir);

    // Sprache und Panel-Optionen gelten nur beim allerersten Start der
    // Instanz. Danach gehören die Werte dem Spiel: Was im Spiel geändert wird,
    // bleibt stehen, statt bei jedem Start von den Launcher-Standardwerten
    // überschrieben zu werden. Schlägt das Schreiben fehl, startet das Spiel
    // trotzdem – beides ist kein Startkriterium.
    let mut options_pending: Option<PathBuf> = None;
    if let Some(game_options) = payload.get("gameOptions").and_then(Value::as_object) {
        let language = game_options
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut pairs = game_settings::options_from_ui(game_options);
        if let Some(keybinds) = game_options.get("keyBindings").and_then(Value::as_object) {
            pairs.extend(game_settings::keybinds_from_ui(keybinds));
        }
        // Pflegt zusätzlich die YOSBR-Vorgabedatei und lehnt ungültige
        // Sprachcodes ab, bevor etwas geschrieben wird. Der Marker folgt erst
        // nach dem Spawn: ein abgebrochener Start darf die Instanz nicht als
        // eingerichtet zurücklassen.
        if let Ok(true) = launcher::apply_options_once(&working_dir, language, &pairs) {
            options_pending = Some(working_dir.clone());
        }

        // Vollbild ist keine Option des Panels, sondern eine Startvorgabe der
        // Instanz. Ohne diesen Eintrag entscheidet allein die options.txt:
        // stand dort zuletzt `fullscreen:false`, startete das Spiel im
        // Fenster, egal was im Launcher eingestellt war.
        if let Some(fullscreen) = game_options.get("fullscreen").and_then(Value::as_bool) {
            let _ = launcher::apply_fullscreen(&working_dir, fullscreen);
        }
    }

    let requested = payload
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("1.21")
        .to_string();
    let mut version_id = instance
        .as_ref()
        .and_then(instance_version_id)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(requested);

    // Alte Profile haben eigene Libraries/Versionen; verwaltete Instanzen
    // teilen sich den Spielordner.
    let content_root = match &instance {
        Some(instance) => instance_content_root(&root, &instance.dir, &version_id),
        None => root.clone(),
    };

    // Fehlt nur das Loader-Profil selbst, wird es aus den Instanzangaben neu
    // erzeugt – das kann der Vanilla-Installer nicht.
    ensure_loader_profile(
        app,
        &root,
        &content_root,
        &mut version_id,
        folder,
        payload,
        started,
    )
    .await?;
    let content_root = match &instance {
        Some(instance) => instance_content_root(&root, &instance.dir, &version_id),
        None => root.clone(),
    };

    // Fehlt die Basisversion oder ist sie unvollständig, lädt der Launcher sie
    // jetzt vollständig nach – ein Start darf nicht daran scheitern, dass
    // Minecraft noch nicht installiert ist.
    ensure_version_for_launch(app, &content_root, &root, &version_id, folder, started).await?;
    let resolved = version::resolve_version(&content_root, &version_id)
        .map_err(|error| format!("Version '{version_id}' ist nicht installiert: {error}."))?;

    let java_hint = payload
        .get("javaPath")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| settings.java_path.clone());
    let runtime = java::find_java_in(&content_root, java_hint.as_deref(), resolved.java_major)
        .await
        .map_err(|error| error.to_string())?;

    let ram = payload
        .get("ram")
        .and_then(Value::as_u64)
        .unwrap_or(settings.memory.max_mb as u64)
        .clamp(512, config::MAX_MEMORY_MB as u64) as u32;
    let memory = MemorySettings::new(settings.memory.min_mb.min(ram), ram);

    let account = match session_manager().load().ok().flatten() {
        Some(session) => session.account(),
        None => {
            let name = payload
                .get("authData")
                .and_then(|auth| auth.get("name"))
                .and_then(Value::as_str)
                .or_else(|| payload.get("profileName").and_then(Value::as_str))
                .unwrap_or("Player");
            Account::offline(name)
        }
    };

    let resolution = payload
        .get("resolution")
        .and_then(|value| {
            let width = value.get("width").and_then(Value::as_u64)?;
            let height = value.get("height").and_then(Value::as_u64)?;
            Some(Resolution {
                width: width as u32,
                height: height as u32,
            })
        })
        .or(settings.resolution);

    let extra_jvm_args: Vec<String> = payload
        .get("extraJvmArgs")
        .and_then(Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let server = payload
        .get("gameOptions")
        .and_then(|options| options.get("joinServer"))
        .and_then(Value::as_str)
        .filter(|host| !host.trim().is_empty())
        .map(|host| {
            let port = payload
                .get("gameOptions")
                .and_then(|options| options.get("joinPort"))
                .and_then(Value::as_u64)
                .unwrap_or(25565) as u16;
            (host.to_string(), port)
        });

    // Quick Play erwartet einen einzelnen Ordnernamen aus `saves/`, nie einen
    // Pfad. Alles andere wird verworfen, statt es an das Spiel zu reichen.
    let quick_play_world = payload
        .get("quickPlayWorld")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|world| {
            !world.is_empty()
                && *world != "."
                && *world != ".."
                && !world.contains('/')
                && !world.contains('\\')
        })
        .map(str::to_string);

    let options = LaunchOptions {
        account,
        memory,
        java: runtime,
        extra_jvm_args,
        extra_game_args: settings.extra_game_args.clone(),
        resolution,
        demo: settings.demo_mode,
        server,
        quick_play_world,
    };

    let plan = launcher::build_launch_plan(&content_root, &version_id, &working_dir, &options)
        .map_err(|error| error.to_string())?;
    let process = launcher::spawn_game(&plan, log_path)
        .await
        .map_err(|error| error.to_string())?;
    Ok((process, options_pending))
}

#[tauri::command]
pub fn kill_game(state: State<'_, LauncherState>, folder_name: String) -> bool {
    let pid = state
        .running
        .lock()
        .ok()
        .and_then(|mut running| running.remove(&folder_name));
    match pid {
        Some(pid) => {
            kill_pid(pid);
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Content
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_java(force_rescan: Option<bool>) -> Value {
    let _ = force_rescan;
    let runtimes = java::detect_all().await;
    Value::Array(
        runtimes
            .into_iter()
            .map(|runtime| {
                json!({
                    "path": runtime.path.to_string_lossy(),
                    "version": runtime.major,
                    "verStr": runtime.version,
                    "majorVersion": runtime.major,
                    "arch": runtime.arch,
                    "vendor": runtime.vendor,
                    "source": "system",
                })
            })
            .collect(),
    )
}

#[tauri::command]
pub fn list_content_files(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let item_type = data.get("type").and_then(Value::as_str).unwrap_or("mods");
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return json!([]);
    };
    let dir = content_dir(&instance_dir, item_type);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_file())
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.sort_by_key(|name| name.to_lowercase());
    json!(names)
}

#[tauri::command]
pub fn delete_content_file(data: Value) -> bool {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let item_type = data.get("type").and_then(Value::as_str).unwrap_or("mods");
    let Ok(name) = data
        .get("fileName")
        .and_then(Value::as_str)
        .ok_or_else(|| "fileName fehlt".to_string())
        .and_then(safe_file_name)
    else {
        return false;
    };
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return false;
    };
    let dir = content_dir(&instance_dir, item_type);
    // Die Oberfläche kennt Dateien mit und ohne `.disabled`, und Windows hält
    // frisch geladene Dateien kurz gesperrt (Virenscanner, Suchindex). Deshalb
    // mehrere Namensvarianten und ein paar Wiederholungen statt eines
    // einzelnen Versuchs.
    let bare = name.trim_end_matches(".disabled").to_string();
    for candidate in [
        name.to_string(),
        format!("{name}.disabled"),
        bare.clone(),
        format!("{bare}.disabled"),
    ] {
        let target = dir.join(&candidate);
        if !target.is_file() {
            continue;
        }
        if let Ok(meta) = std::fs::metadata(&target) {
            if meta.permissions().readonly() {
                let mut permissions = meta.permissions();
                permissions.set_readonly(false);
                let _ = std::fs::set_permissions(&target, permissions);
            }
        }
        for attempt in 0..3 {
            if std::fs::remove_file(&target).is_ok() {
                // Die Erkennung hängt am Dateinamen. Ein zurückbleibender
                // Eintrag gäbe einer später gleichnamigen Datei das falsche
                // Projekt samt Name und Icon.
                let mut identities = mods::cache::IdentityCache::load(&instance_dir);
                let kind = content_kind(item_type);
                let mut removed = false;
                for name in [
                    candidate.clone(),
                    format!("{candidate}.disabled"),
                    bare.clone(),
                    format!("{bare}.disabled"),
                ] {
                    removed |= identities.remove(&format!("{kind}/{name}"));
                }
                if removed {
                    identities.save(&instance_dir);
                }
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(120 * (attempt + 1)));
        }
    }
    false
}

/// Schaltet eine Inhaltsdatei auf der Platte an oder aus.
///
/// Der Loader kennt nur den Dateinamen: deaktiviert heißt `x.jar.disabled`.
/// Ohne dieses Umbenennen änderte die Oberfläche nur ihre eigene Liste, das
/// Spiel lud die Datei aber weiter – und der nächste Platten-Scan machte den
/// Schalter wieder rückgängig.
#[tauri::command]
pub fn set_content_enabled(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let item_type = data.get("type").and_then(Value::as_str).unwrap_or("mods");
    let enabled = data
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let Some(name) = data.get("fileName").and_then(Value::as_str) else {
        return json!({"success": false, "error": "fileName fehlt", "code": "invalid-name"});
    };
    let name = match safe_file_name(name) {
        Ok(name) => name,
        Err(error) => return json!({"success": false, "error": error, "code": "invalid-name"}),
    };
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return json!({"success": false, "error": "Ungültiger Instanzname.", "code": "invalid-name"});
    };
    match toggle_content_file(&instance_dir, item_type, name, enabled) {
        Ok(file_name) => json!({"success": true, "fileName": file_name}),
        Err(error) => error,
    }
}

/// Die reine Plattenarbeit des Schalters: umbenennen und die Erkennung
/// mitziehen. Getrennt vom Tauri-Command, damit sie ohne Spielwurzel prüfbar
/// bleibt.
pub(crate) fn toggle_content_file(
    instance_dir: &Path,
    item_type: &str,
    name: &str,
    enabled: bool,
) -> std::result::Result<String, Value> {
    let kind = content_kind(item_type);
    let dir = instance_dir.join(kind);
    let bare = name.trim_end_matches(".disabled");
    let (from_name, to_name) = if enabled {
        (format!("{bare}.disabled"), bare.to_string())
    } else {
        (bare.to_string(), format!("{bare}.disabled"))
    };
    let from = dir.join(&from_name);
    let to = dir.join(&to_name);
    if !from.is_file() {
        // Die Datei liegt schon im gewünschten Zustand; das ist kein Fehler.
        if to.is_file() {
            return Ok(to_name);
        }
        return Err(
            json!({"success": false, "error": "Datei nicht gefunden.", "code": "not-found"}),
        );
    }
    if let Err(error) = std::fs::rename(&from, &to) {
        return Err(json!({"success": false, "error": error.to_string(), "code": "io"}));
    }
    // Die Erkennung hängt am Dateinamen; nach dem Umbenennen stünden sonst
    // Name und Icon nicht mehr in der Liste, bis erneut gesucht wird.
    let mut identities = mods::cache::IdentityCache::load(instance_dir);
    if identities.rename(&format!("{kind}/{from_name}"), &format!("{kind}/{to_name}")) {
        identities.save(instance_dir);
    }
    Ok(to_name)
}

/// Diagnose einer Instanz. Der Bericht ist bewusst Klartext: Die Oberfläche
/// zeigt ihn unverändert an und bietet nur Aktionen an, die sie wirklich kann.
#[tauri::command]
pub fn instance_doctor(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let Ok(instance) = manager(&root).load(folder) else {
        return json!({"error": "Instanz nicht gefunden."});
    };
    json!(doctor::examine(&root, &instance))
}

/// Behebt, was der Launcher selbst beheben kann, und liefert den neuen Bericht.
#[tauri::command]
pub fn doctor_fix(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let action = data.get("action").and_then(Value::as_str).unwrap_or("");
    let Ok(instance) = manager(&root).load(folder) else {
        return json!({"error": "Instanz nicht gefunden."});
    };
    match action {
        "resource-packs" => {
            let _ = launcher::apply_resource_packs(&instance.dir);
        }
        other => {
            return json!({"error": format!("Unbekannte Aktion: {other}")});
        }
    }
    json!(doctor::examine(&root, &instance))
}

/// Schaltet ein Resourcepack in der `options.txt` an oder aus.
#[tauri::command]
pub fn set_resource_pack_enabled(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return json!({"success": false, "error": "Ungültiger Instanzname."});
    };
    let Some(name) = data.get("fileName").and_then(Value::as_str) else {
        return json!({"success": false, "error": "fileName fehlt"});
    };
    let enabled = data
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match launcher::set_resource_pack_enabled(&instance_dir, name, enabled) {
        Ok(changed) => json!({
            "success": true,
            "changed": changed,
            "selected": launcher::selected_resource_packs(&instance_dir),
        }),
        Err(error) => json!({"success": false, "error": error.to_string()}),
    }
}

/// Wo die Cosmetics-Pakete im Spiel ankommen – pro Instanz.
///
/// Ohne diese Sicht ist nicht erkennbar, warum ein Paket in der Bibliothek liegt
/// und im Spiel trotzdem nichts passiert.
#[tauri::command]
pub fn cosmetics_instances() -> Value {
    let root = load_rust_settings().game_root;
    let Ok(list) = manager(&root).list() else {
        return json!([]);
    };
    let excluded = cosmetics_excluded_instances();
    let mut rows = Vec::new();
    for instance in &list {
        let version_id = instance_version_id(instance).unwrap_or_default();
        let content_root = instance_content_root(&root, &instance.dir, &version_id);
        let minecraft = version::resolve_version(&content_root, &version_id)
            .ok()
            .map(|resolved| resolved.minecraft_version);
        let fabric = version_id.to_ascii_lowercase().contains("fabric");
        let excluded_here = excluded
            .iter()
            .any(|name| name.trim().eq_ignore_ascii_case(instance.name.trim()));
        rows.push(json!({
            "folderName": instance.dir.file_name().map(|name| name.to_string_lossy().to_string()),
            "name": instance.name,
            "versionId": version_id,
            "minecraftVersion": minecraft,
            "fabric": fabric,
            "excluded": excluded_here,
            "supported": fabric && minecraft.as_deref() == Some("26.3"),
            "modBundled": instances::cosmetics_mod_is_bundled(&instance.dir),
            "modForeign": instances::cosmetics_mod_is_foreign(&instance.dir),
            "fabricApi": instances::has_fabric_api(&instance.dir),
        }));
    }
    json!(rows)
}

/// Mehr Hashes pro Anfrage bringt nichts: die Liste ist eine Momentaufnahme
/// des Tabs, und ein Fehlschlag soll nicht den ganzen Tab blockieren.
const IDENTIFY_BATCH: usize = 400;

/// Trägt eine erkannte Mod in die Bestandsdatei ein und hält den Dateinamen
/// aktuell. Ohne das blieb nach einem Update oder einer gecachten Erkennung
/// die Projekt-ID an der alten Datei hängen; der Mod galt dann im Browser
/// wieder als "nicht installiert".
fn remember_identified_mod(
    ledger: &mut mods::ModLedger,
    identified: &mods::identify::Identified,
    file_name: &str,
) -> bool {
    if identified.project_id.trim().is_empty() {
        return false;
    }
    let Some(source) = mods::ModSource::parse(&identified.source) else {
        return false;
    };
    let previous = ledger.find(&identified.project_id).cloned();
    // Eine Identifikation ohne Versionsnummer darf die bekannte nicht löschen.
    let version_number = if identified.version_number.trim().is_empty() {
        previous
            .as_ref()
            .map(|record| record.version_number.clone())
            .unwrap_or_default()
    } else {
        identified.version_number.clone()
    };
    if previous.as_ref().is_some_and(|record| {
        record.file_name == file_name
            && record.source == source
            && record.version_number == version_number
    }) {
        return false;
    }
    ledger.upsert(mods::ModRecord {
        file_name: file_name.to_string(),
        source,
        project_id: identified.project_id.clone(),
        version_id: previous
            .as_ref()
            .map(|record| record.version_id.clone())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| file_name.to_string()),
        version_number,
        installed_at: previous
            .as_ref()
            .map(|record| record.installed_at)
            .unwrap_or_default(),
        required_by: previous
            .map(|record| record.required_by)
            .unwrap_or_default(),
    });
    true
}

/// Eine Datei auf der Platte, benannt wie sie in der Oberfläche erscheint.
/// Deaktivierte Dateien heißen `paket.jar.disabled`; ihr Inhalt ist aber das
/// unveränderte Paket, deshalb wird für den Abgleich ohne Endung geprüft.
fn identify_candidate(path: &Path, display_name: &str) -> Option<mods::identify::Candidate> {
    let bytes = std::fs::read(path).ok()?;
    let match_name = display_name
        .strip_suffix(".disabled")
        .unwrap_or(display_name)
        .to_string();
    Some(mods::identify::Candidate {
        file_name: match_name,
        sha1: bamboo_launcher::download::sha1_hex(&bytes),
        fingerprint: mods::identify::curseforge_fingerprint(&bytes),
    })
}

/// Ordnet installierte Dateien ihren Projekten zu, damit der Inhalt-Tab Name,
/// Version, Quelle und Cover zeigt statt "Lokal". Unbekannte Dateien fehlen
/// einfach in der Antwort.
#[tauri::command]
pub async fn identify_content_files(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let Ok(instance) = instance_dir_or(&root, folder) else {
        return json!({});
    };

    let mut wanted: Vec<(String, String)> = Vec::new();
    for entry in data
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let Some(file_name) = entry.get("fileName").and_then(Value::as_str) else {
            continue;
        };
        if safe_file_name(file_name).is_err() {
            continue;
        }
        let item_type = entry.get("type").and_then(Value::as_str).unwrap_or("mods");
        wanted.push((file_name.to_string(), item_type.to_string()));
    }
    wanted.truncate(IDENTIFY_BATCH);

    // Derselbe Dateiname kann in zwei Ordnern liegen (Mod und Resourcepack
    // mit gleichem Namen); der erste Treffer zählt.
    let mut cache = mods::cache::IdentityCache::load(&instance);
    let mut ledger = mods::ModLedger::load(&instance).unwrap_or_default();
    let mut ledger_dirty = false;
    let mut answer = serde_json::Map::new();
    let mut candidates: Vec<(
        String,
        String,
        mods::identify::Candidate,
        Option<instances::ModMetadata>,
        u64,
        u64,
    )> = Vec::new();

    for (file_name, item_type) in wanted {
        let dir = content_dir(&instance, &item_type);
        // Ein Profil kann die Datei mit oder ohne "deaktiviert"-Endung nennen.
        let mut paths = vec![dir.join(&file_name)];
        match file_name.strip_suffix(".disabled") {
            Some(base) => paths.push(dir.join(base)),
            None => paths.push(dir.join(format!("{file_name}.disabled"))),
        }
        let Some(path) = paths.iter().find(|path| path.is_file()) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let (size, modified) = file_stamp(&meta);
        // Der Cache-Schlüssel nennt die Datei, wie sie wirklich auf der
        // Platte heißt: sonst traf ein Aufruf mit „x.jar“ den Eintrag von
        // „x.jar.disabled“ nie wieder, und jede Sitzung suchte erneut.
        let kind = content_kind(&item_type);
        let actual_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| file_name.clone());
        let cache_key = format!("{kind}/{actual_name}");
        // Unveränderte Dateien kosten keinen Netzaufruf; der Tab zeigt ihren
        // Namen auch dann, wenn Modrinth oder CurseForge gerade nicht antworten.
        if let Some(identified) = cache.get(&cache_key, size, modified) {
            // Auch ein Cache-Treffer muss die Bestandsdatei reparieren: Sie
            // kann fehlen oder noch den alten Dateinamen tragen.
            if kind == "mods" {
                let ledger_name = actual_name
                    .strip_suffix(".disabled")
                    .unwrap_or(&actual_name);
                if remember_identified_mod(&mut ledger, identified, ledger_name) {
                    ledger_dirty = true;
                }
            }
            answer.insert(file_name, identified_json(identified));
            continue;
        }

        // Name und Version stehen meist in der Datei selbst. Ohne diesen
        // Blick hinein bliebe eine unbekannte Mod namenlos.
        let metadata = if item_type.starts_with("mod") {
            instances::read_mod_metadata(path)
        } else {
            None
        };
        let Some(candidate) = identify_candidate(path, &file_name) else {
            continue;
        };
        candidates.push((file_name, cache_key, candidate, metadata, size, modified));
    }

    if !candidates.is_empty() {
        let batch: Vec<mods::identify::Candidate> = candidates
            .iter()
            .map(|(_, _, candidate, _, _, _)| candidate.clone())
            .collect();
        let found = mods::identify::identify_with_keys(&batch, curseforge_api_keys()).await;

        for (display_name, cache_key, candidate, metadata, size, modified) in candidates {
            if let Some(identified) = found.get(&candidate.file_name) {
                let is_mod_file = cache_key.starts_with("mods/");
                cache.insert(cache_key, size, modified, identified.clone());
                // Persist the identity next to the file. The renderer may only
                // cache it in memory, and the next app start reads the ledger,
                // not that memory. Without this a downloaded mod lost its
                // project id and looked uninstalled in search again.
                if is_mod_file {
                    if remember_identified_mod(&mut ledger, identified, &candidate.file_name) {
                        ledger_dirty = true;
                    }
                }
                answer.insert(display_name, identified_json(identified));
                continue;
            }
            // Kein Treffer bei Modrinth oder CurseForge heißt nicht namenlos:
            // Name und Version stehen in der Jar. Nur eine Datei ohne beides
            // bleibt ohne Quelle, und nur die heißt in der Oberfläche "Lokal".
            let Some(metadata) = metadata else {
                continue;
            };
            let name = metadata.name.or(metadata.id).unwrap_or_default();
            let version = metadata.version.unwrap_or_default();
            if name.is_empty() && version.is_empty() {
                continue;
            }
            // Nicht im Cache: kommt später ein API-Key dazu, wird die Datei
            // beim nächsten Öffnen erneut bei den Quellen gesucht.
            answer.insert(
                display_name,
                json!({
                    "source": "",
                    "projectId": "",
                    "slug": "",
                    "name": name,
                    "iconUrl": "",
                    "versionNumber": version,
                }),
            );
        }
    }

    cache.save(&instance);
    if ledger_dirty {
        let _ = ledger.save(&instance);
    }
    Value::Object(answer)
}

fn file_stamp(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::time::UNIX_EPOCH;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    (meta.len(), modified)
}

fn identified_json(identified: &mods::identify::Identified) -> Value {
    json!({
        "source": identified.source.clone(),
        "projectId": identified.project_id.clone(),
        "slug": identified.slug.clone(),
        "name": identified.name.clone(),
        "iconUrl": identified.icon_url.clone(),
        "versionNumber": identified.version_number.clone(),
    })
}

/// Sammelprüfung für Updates: eine Anfrage für alle Dateien der Instanz statt
/// einer Versionsliste pro Mod. Was Modrinth nicht kennt, fehlt in der Antwort;
/// die Oberfläche fragt diese Reste einzeln nach.
#[tauri::command]
pub async fn check_mod_updates(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return json!({ "resolved": [], "updates": [] });
    };
    let instance = manager(&root).load(folder).ok();
    let version_id = instance
        .as_ref()
        .and_then(instance_version_id)
        .or_else(|| {
            data.get("versionId")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();

    // Für das Update zählt, was die Instanz laden kann: sonst schlägt Modrinth
    // eine Version für eine andere Minecraft-Version oder einen anderen Loader
    // vor, die das Spiel anschließend nicht startet.
    let content_root = instance_content_root(&root, &instance_dir, &version_id);
    let minecraft_version = version::resolve_version(&content_root, &version_id)
        .ok()
        .map(|resolved| resolved.minecraft_version);
    let loader = mods::detect_instance_loader(&content_root, &version_id);

    let mut files: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for item_type in ["mods", "resourcepacks", "shaderpacks", "datapacks"] {
        let Ok(entries) = std::fs::read_dir(content_dir(&instance_dir, item_type)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(candidate) = identify_candidate(&path, &name) else {
                continue;
            };
            if candidate.sha1.is_empty() {
                continue;
            }
            // Deaktivierte Dateien heißen `paket.jar.disabled`; die Oberfläche
            // kennt sie mit und ohne Endung, deshalb zählt beides.
            for alias in [name.clone(), candidate.file_name.clone()] {
                if seen.iter().any(|known| known == &alias) {
                    continue;
                }
                seen.push(alias.clone());
                files.push((alias, candidate.sha1.clone()));
            }
        }
    }
    files.truncate(IDENTIFY_BATCH);
    if files.is_empty() {
        return json!({ "resolved": [], "updates": [] });
    }

    let report = mods::updates::check(&files, minecraft_version.as_deref(), loader)
        .await
        .unwrap_or_default();
    json!({
        "resolved": report.resolved,
                    "updates": report
            .updates
            .into_iter()
            .map(|entry| json!({
                "file": entry.file,
                "projectId": entry.project_id,
                "versionNumber": entry.version_number,
                "versionId": entry.version_id,
                "gameVersions": entry.game_versions,
                "loaders": entry.loaders,
                "url": entry.url,
                "fileName": entry.file_name,
            }))
            .collect::<Vec<Value>>(),
    })
}

async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .user_agent(format!("BambooLauncher/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Download fehlgeschlagen: HTTP {}",
            response.status()
        ));
    }
    Ok(response
        .bytes()
        .await
        .map_err(|error| error.to_string())?
        .to_vec())
}

async fn download_to(url: &str, dest: &Path) -> Result<u64, String> {
    let bytes = fetch_bytes(url).await?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(dest, &bytes).map_err(|error| error.to_string())?;
    Ok(bytes.len() as u64)
}

// ---------------------------------------------------------------------------
// CurseForge
// ---------------------------------------------------------------------------

/// Jeder Build bringt dieselben CurseForge-Keys mit.
///
/// Niemand muss einen eigenen Key eintragen: die eingebetteten Keys gelten für
/// alle Nutzer. `BAMBOO_CURSEFORGE_API_KEY` überschreibt sie ausschließlich
/// für Entwicklung und Tests. Gespeicherte Keys aus älteren Fassungen werden
/// bewusst nicht mehr befragt – ein dort abgelaufener Key hat schon einmal den
/// gültigen Build-Key verdrängt und die Mod-Suche lahmgelegt.
pub(crate) fn curseforge_api_keys() -> Vec<String> {
    if let Ok(value) = std::env::var("BAMBOO_CURSEFORGE_API_KEY") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return vec![value];
        }
    }
    config::bundled_curseforge_api_keys()
}

/// Erster Key – für Aufrufer, die nur einen einzelnen brauchen.
pub(crate) fn curseforge_api_key() -> Option<String> {
    curseforge_api_keys().into_iter().next()
}

/// Fehlerform, die `ui/src/lib/curseforge.ts` in Titel und Text übersetzt.
fn curseforge_failure(error: &mods::ModError) -> Value {
    let (code, status) = match error {
        mods::ModError::MissingApiKey => ("missing-key", None),
        mods::ModError::Unauthorized { status, .. } => ("invalid-key", Some(*status)),
        mods::ModError::RateLimited { .. } => ("rate-limited", None),
        mods::ModError::Http { status, .. } => ("http", Some(*status)),
        mods::ModError::Network { .. } => ("network", None),
        _ => ("http", None),
    };
    let mut payload = json!({"error": error.to_string(), "code": code});
    if let Some(status) = status {
        payload["status"] = json!(status);
    }
    payload
}

fn curseforge_client() -> std::result::Result<mods::CurseForgeClient, Value> {
    mods::CurseForgeClient::new_with_keys(curseforge_api_keys())
        .map_err(|error| curseforge_failure(&error))
}

#[tauri::command]
pub async fn curseforge_search(payload: Option<Value>) -> Value {
    let payload = payload.unwrap_or_else(|| json!({}));
    let text = payload
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let sort = payload
        .get("sortBy")
        .and_then(Value::as_str)
        .unwrap_or("6")
        .to_string();
    let index = payload.get("index").and_then(Value::as_u64).unwrap_or(0);
    let page_size = payload
        .get("pageSize")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 50);
    // `modFilter` ist die CurseForge-Klassen-ID aus dem Projekttyp-Filter.
    let class_id = payload
        .get("modFilter")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            payload
                .get("classId")
                .and_then(Value::as_u64)
                .map(|id| id.to_string())
        })
        .unwrap_or_else(|| "6".to_string());

    let client = match curseforge_client() {
        Ok(client) => client,
        Err(failure) => return failure,
    };
    let mut params = vec![
        ("gameId", "432".to_string()),
        ("classId", class_id),
        ("searchFilter", text),
        ("index", index.to_string()),
        ("pageSize", page_size.to_string()),
        ("sortField", sort),
        ("sortOrder", "desc".to_string()),
    ];
    if let Some(version) = payload.get("gameVersion").and_then(Value::as_str) {
        if !version.trim().is_empty() {
            params.push(("gameVersion", version.to_string()));
        }
    }
    if let Some(loader) = payload.get("modLoaderType").and_then(Value::as_u64) {
        params.push(("modLoaderType", loader.to_string()));
    }

    match client.get_json("/mods/search", &params).await {
        Ok(value) => value,
        Err(error) => curseforge_failure(&error),
    }
}

#[tauri::command]
pub async fn curseforge_project(mod_id: String) -> Value {
    let id = match mod_id.trim().parse::<u64>() {
        Ok(id) => id,
        Err(_) => return json!({"error": "Ungültige CurseForge-Projekt-ID.", "code": "http"}),
    };
    let client = match curseforge_client() {
        Ok(client) => client,
        Err(failure) => return failure,
    };
    match client.get_json(&format!("/mods/{id}"), &[]).await {
        // Die Oberfläche liest das Projekt direkt, nicht das `data`-Envelope.
        Ok(value) => value.get("data").cloned().unwrap_or(value),
        Err(error) => curseforge_failure(&error),
    }
}

#[tauri::command]
pub async fn curseforge_files(
    mod_id: String,
    game_version: Option<String>,
    mod_loader_type: Option<u32>,
) -> Value {
    let id = match mod_id.trim().parse::<u64>() {
        Ok(id) => id,
        Err(_) => return json!({"error": "Ungültige CurseForge-Projekt-ID.", "code": "http"}),
    };
    let client = match curseforge_client() {
        Ok(client) => client,
        Err(failure) => return failure,
    };
    let mut params = vec![("index", "0".to_string()), ("pageSize", "50".to_string())];
    if let Some(version) = game_version.filter(|value| !value.trim().is_empty()) {
        params.push(("gameVersion", version));
    }
    if let Some(loader) = mod_loader_type {
        params.push(("modLoaderType", loader.to_string()));
    }
    match client.get_json(&format!("/mods/{id}/files"), &params).await {
        Ok(value) => value.get("data").cloned().unwrap_or_else(|| json!([])),
        Err(error) => curseforge_failure(&error),
    }
}

/// Löst die CurseForge-Datei-ID in einen Download auf. Der API-Endpunkt für
/// die Datei nennt Name, SHA-1 und die vom Autor erlaubte Download-Adresse.
async fn resolve_curseforge_file(
    project_id: &str,
    file_id: u64,
) -> std::result::Result<(String, Option<String>, Option<u64>), Value> {
    let client = curseforge_client()?;
    let version = mods::ModProvider::version(&client, project_id, &file_id.to_string())
        .await
        .map_err(|error| curseforge_failure(&error))?;
    let file = mods::ModProvider::download(&client, &version)
        .await
        .map_err(|error| curseforge_failure(&error))?;
    Ok((file.url, file.sha1, file.size))
}

#[tauri::command]
pub async fn install_mod(app: AppHandle, data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data
        .get("folderName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let item_type = data
        .get("itemType")
        .and_then(Value::as_str)
        .unwrap_or("mods")
        .to_string();
    let is_mod = item_type == "mod" || item_type == "mods";
    let mut url = data
        .get("downloadUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut sha1: Option<String> = None;
    let curseforge_file_id = data
        .get("curseforgeFileId")
        .and_then(Value::as_u64)
        .filter(|id| *id > 0);
    let project_id = data
        .get("projectId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let requested_source = data
        .get("source")
        .and_then(Value::as_str)
        .and_then(mods::ModSource::parse);
    let project_version_id = data
        .get("projectVersionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let version_number = data
        .get("versionNumber")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    // Titel, Slug und Icon kennt die Oberfläche beim Installieren bereits.
    // Sie werden neben dem Bestand abgelegt, damit der Inhalt-Tab sie nach
    // einem Neustart ohne neue Suche zeigt.
    let project_title = data
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let project_slug = data
        .get("slug")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let project_icon = data
        .get("iconUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let Ok(filename) = data
        .get("filename")
        .and_then(Value::as_str)
        .ok_or_else(|| "filename fehlt".to_string())
        .and_then(safe_file_name)
    else {
        return json!({"success": false, "error": "Ungültiger Dateiname.", "code": "invalid-name"});
    };

    // CurseForge-Mods kommen nur mit der Datei-ID an; die Adresse darf der
    // Autor verweigern, deshalb wird sie über die API aufgelöst und geprüft.
    if let Some(file_id) = curseforge_file_id {
        if project_id.is_empty() {
            return json!({"success": false, "error": "CurseForge-Projekt-ID fehlt.", "code": "invalid-project"});
        }
        match resolve_curseforge_file(&project_id, file_id).await {
            Ok((resolved, hash, _size)) => {
                url = resolved;
                sha1 = hash;
            }
            Err(failure) => {
                let mut failure = failure;
                failure["success"] = json!(false);
                return failure;
            }
        }
    }

    if url.is_empty() {
        return json!({"success": false, "error": "Diese Mod hat keine direkte Download-URL.", "code": "no-url"});
    }

    let Ok(instance_dir) = instance_dir_or(&root, &folder) else {
        return json!({
            "success": false,
            "error": "Ungültiger Instanzname.",
            "code": "invalid-name"
        });
    };
    let dir = content_dir(&instance_dir, &item_type);
    let dest = dir.join(filename);
    let task_id = data
        .get("taskId")
        .and_then(Value::as_str)
        .unwrap_or(&folder)
        .to_string();
    let _ = app.emit(
        "background-task-progress",
        json!({"id": task_id, "percent": 10, "label": filename}),
    );

    let mut spec = FileSpec::new(&dest, &url);
    if let Some(hash) = sha1 {
        spec = spec.with_sha1(hash);
    }
    // Der CDN verlangt seit Juli 2026 einen Key; er geht nur an
    // `*.forgecdn.net`, nie an eine fremde Download-Adresse.
    let downloader = FileDownloader::new().with_forge_api_key(if curseforge_file_id.is_some() {
        curseforge_api_key()
    } else {
        None
    });
    match downloader.download_all(vec![spec], |_| {}).await {
        Ok(_) => {
            // Ressourcenpakete landen im Ordner, aber Minecraft lädt nur, was
            // in der options.txt steht. Sofort auswählen und für den nächsten
            // Start vormerken, falls das Spiel gerade läuft und die Datei beim
            // Beenden überschreibt.
            if item_type == "resourcepacks" || item_type == "resourcepack" {
                let _ = launcher::remember_resource_pack(&instance_dir, &filename);
                let _ = launcher::enable_resource_pack(&instance_dir, &filename);
            }
            // Eine Quelle gehört zu jeder Installation, nicht nur zum
            // Bestand: auch Ressourcenpakete sollen nach einem Neustart ihr
            // Projekt kennen. Eine numerische ID ohne Quelle ist CurseForge.
            let mod_source = requested_source
                .or_else(|| {
                    curseforge_file_id
                        .is_some()
                        .then_some(mods::ModSource::CurseForge)
                })
                .or_else(|| {
                    (!project_id.is_empty() && project_id.chars().all(|ch| ch.is_ascii_digit()))
                        .then_some(mods::ModSource::CurseForge)
                })
                .unwrap_or(mods::ModSource::Modrinth);
            // A download from the browser must update the same ledger the
            // modpack/CLI installer uses. Without this record the file loses
            // its project id on the next app start, which made it show up as
            // "not installed" in search and as a second copy after updates.
            if is_mod && !project_id.is_empty() {
                let mut ledger = mods::ModLedger::load(&instance_dir).unwrap_or_default();
                let previous = ledger.find(&project_id).cloned();
                if let Some(record) = &previous {
                    if record.file_name != filename {
                        remove_content_variants(&dir, &record.file_name);
                        // Die Erkennung hängt am Dateinamen; der alte Eintrag
                        // gehört zur entfernten Datei und würde einer später
                        // gleichnamigen ein falsches Projekt zuschreiben.
                        let mut identities = mods::cache::IdentityCache::load(&instance_dir);
                        if identities.remove(&format!(
                            "{}/{}",
                            content_kind(&item_type),
                            record.file_name
                        )) {
                            identities.save(&instance_dir);
                        }
                    }
                }
                // An old disabled copy would otherwise sit next to the fresh
                // enabled jar and make Minecraft load the same mod twice.
                let _ = std::fs::remove_file(dir.join(format!("{filename}.disabled")));
                ledger.upsert(mods::ModRecord {
                    file_name: filename.to_string(),
                    source: mod_source,
                    project_id: project_id.clone(),
                    version_id: if project_version_id.is_empty() {
                        filename.to_string()
                    } else {
                        project_version_id.clone()
                    },
                    version_number: if version_number.is_empty() {
                        filename.to_string()
                    } else {
                        version_number.clone()
                    },
                    installed_at: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_secs())
                        .unwrap_or(0),
                    required_by: previous
                        .map(|record| record.required_by)
                        .unwrap_or_default(),
                });
                let _ = ledger.save(&instance_dir);
            }
            if !project_id.is_empty() {
                // Der Inhalt-Tab liest `bamboo/identified.json`; ohne diesen
                // Eintrag stünden nach einem Neustart wieder JAR-Name und
                // Platzhalter ohne Icon in der Liste.
                let key = format!("{}/{filename}", content_kind(&item_type));
                let stem = filename
                    .trim_end_matches(".jar")
                    .trim_end_matches(".zip")
                    .to_string();
                let (size, modified) = file_size_and_mtime(&dest);
                let mut identities = mods::cache::IdentityCache::load(&instance_dir);
                // Die Oberfläche kennt bei Ressourcen- und Shaderpaketen vor
                // der Erkennung teils nur den Dateinamen als Titel. Ein schon
                // erkannter Projektname darf deshalb nicht überschrieben
                // werden, sonst zeigte die Liste nach einem Update den
                // Dateinamen statt des Projekttitels.
                // Nur der Eintrag desselben Projekts darf Titel, Slug und
                // Icon spenden; sonst verband ein Update das neue Projekt
                // mit dem Namen des alten.
                let known = identities
                    .peek(&key)
                    .filter(|entry| !entry.project_id.is_empty() && entry.project_id == project_id);
                let keep = |incoming: &str, old: Option<&str>| -> String {
                    let incoming = incoming.trim();
                    if !incoming.is_empty() && incoming != stem {
                        return incoming.to_string();
                    }
                    old.unwrap_or("").trim().to_string()
                };
                let name = keep(&project_title, known.map(|entry| entry.name.as_str()));
                let slug = keep(&project_slug, known.map(|entry| entry.slug.as_str()));
                let icon_url = keep(&project_icon, known.map(|entry| entry.icon_url.as_str()));
                identities.insert(
                    key,
                    size,
                    modified,
                    mods::identify::Identified {
                        source: mod_source.slug().to_string(),
                        project_id: project_id.clone(),
                        slug,
                        name,
                        icon_url,
                        version_number: version_number.clone(),
                    },
                );
                identities.save(&instance_dir);
            }
            let _ = app.emit(
                "background-task-progress",
                json!({"id": task_id, "percent": 100, "label": filename}),
            );
            json!({"success": true, "path": dest.to_string_lossy()})
        }
        Err(error) => {
            json!({"success": false, "error": error.to_string(), "code": "download-failed"})
        }
    }
}

#[tauri::command]
pub async fn upload_local_mod(data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data.get("folderName").and_then(Value::as_str).unwrap_or("");
    let item_type = data
        .get("itemType")
        .and_then(Value::as_str)
        .unwrap_or("mods");
    let Some(source) = data.get("filePath").and_then(Value::as_str) else {
        return json!({"success": false, "error": "Keine Datei ausgewählt.", "code": "no-file"});
    };
    let source = PathBuf::from(source);
    let Some(name) = source
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
    else {
        return json!({"success": false, "error": "Ungültige Datei.", "code": "invalid-file"});
    };
    let Ok(instance_dir) = instance_dir_or(&root, folder) else {
        return json!({
            "success": false,
            "error": "Ungültiger Instanzname.",
            "code": "invalid-name"
        });
    };
    let dir = content_dir(&instance_dir, item_type);
    if let Err(error) = std::fs::create_dir_all(&dir) {
        return json!({"success": false, "error": error.to_string(), "code": "io"});
    }
    match std::fs::copy(&source, dir.join(&name)) {
        Ok(_) => {
            if item_type == "resourcepacks" || item_type == "resourcepack" {
                let _ = launcher::remember_resource_pack(&instance_dir, &name);
                let _ = launcher::enable_resource_pack(&instance_dir, &name);
            }
            json!({"success": true, "fileName": name, "itemType": item_type})
        }
        Err(error) => json!({"success": false, "error": error.to_string(), "code": "io"}),
    }
}

#[tauri::command]
pub async fn install_modpack(app: AppHandle, data: Value) -> Value {
    let root = load_rust_settings().game_root;
    let folder = data
        .get("folderName")
        .and_then(Value::as_str)
        .unwrap_or("Modpack")
        .to_string();
    // Die Oberfläche schickt bei einem Versionswechsel `mode: "update"`; ohne
    // diesen Zweig würde ein vorhandener Ordner als Namenskonflikt enden.
    let mode = data
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("install");
    let Some(url) = data.get("mrpackUrl").and_then(Value::as_str) else {
        return json!({"success": false, "error": "Keine Modpack-URL.", "code": "no-url"});
    };

    let backup = if mode == "update" {
        let manager = InstanceManager::new(root.join("instances"));
        let Ok(instance) = manager.load(&folder) else {
            return json!({"success": false, "error": "Instanz nicht gefunden.", "code": "not-found"});
        };
        match BackupManager::new(&instance.dir).create("Vor Pack-Update", DEFAULT_KEEP) {
            Ok(entry) => entry,
            Err(error) => {
                return json!({
                    "success": false,
                    "error": format!("Sicherung fehlgeschlagen: {error}"),
                    "code": "backup-failed"
                })
            }
        }
    } else {
        None
    };

    let cache = config::default_cache_dir().join("modpacks");
    let _ = std::fs::create_dir_all(&cache);
    let archive = cache.join(format!("{}.mrpack", token_store::now_ms()));
    let _ = app.emit(
        "modpack-install-progress",
        json!({"folderName": folder, "percent": 5, "label": "Modpack wird geladen"}),
    );
    if let Err(error) = download_to(url, &archive).await {
        return json!({"success": false, "error": error, "code": "download-failed"});
    }

    let progress_app = app.clone();
    let progress_folder = folder.clone();
    let importer = ModpackImporter::new(config::default_cache_dir())
        .with_curseforge_keys(curseforge_api_keys())
        .with_install_progress(move |event| {
            let percent = if event.progress.total == 0 {
                0
            } else {
                (event.progress.completed * 100 / event.progress.total) as u32
            };
            let _ = progress_app.emit(
                "modpack-install-progress",
                json!({
                    "folderName": progress_folder,
                    "percent": percent,
                    "label": event.step.label(),
                }),
            );
        });

    let response = if mode == "update" {
        match importer.update(&root, &archive, &folder).await {
            Ok(report) => json!({
                "success": true,
                "mode": "update",
                "folderName": report.instance.name,
                "packVersion": report.pack_version,
                "mcVersion": report.minecraft_version,
                "loader": report.loader.map(loader_label),
                "loaderVersion": report.loader_version,
                "versionId": report.version_id,
                "added": report.added,
                "updated": report.updated,
                "removed": report.removed,
                "kept": report.kept,
                "downloadedBytes": report.downloaded_bytes,
                "index": { "files": report.index_files },
                "overrideFiles": report.override_files,
                "warnings": warnings_of(&report.failures),
                "backup": backup,
            }),
            Err(error) => json!({
                "success": false,
                "error": error.to_string(),
                "code": "update-failed"
            }),
        }
    } else {
        match importer.import(&root, &archive, Some(&folder)).await {
            Ok(report) => json!({
                "success": true,
                "modCount": report.files,
                "mcVersion": report.minecraft_version,
                "loader": report.loader.map(loader_label),
                "loaderVersion": report.loader_version,
                "versionId": report.version_id,
                "folderName": report.instance.name,
                // Index und Overrides mischen die Inhaltsliste der Instanz. Ohne
                // sie sähe ein fertig installiertes Pack leer aus, obwohl alle
                // Dateien (auch FancyMenu-/Drippy-Konfigurationen) auf der Platte
                // liegen.
                "index": { "files": report.index_files },
                "overrideFiles": report.override_files,
                "warnings": warnings_of(&report.failures),
                "backup": backup,
            }),
            Err(error) => json!({
                "success": false,
                "error": error.to_string(),
                "code": "import-failed"
            }),
        }
    };
    let _ = std::fs::remove_file(&archive);
    response
}

/// Übersprungene Pack-Dateien als fertige Zeilen für die Oberfläche.
fn warnings_of(failures: &[bamboo_launcher::modpack::curseforge::FileFailure]) -> Vec<String> {
    failures
        .iter()
        .map(bamboo_launcher::modpack::curseforge::FileFailure::message)
        .collect()
}

// ---------------------------------------------------------------------------
// Cosmetics
// ---------------------------------------------------------------------------

/// Katalog und Pakete liegen im öffentlichen Shop-Repo. Der Katalog ist
/// zusätzlich in den Launcher einkompiliert: ein GitHub-Ausfall oder ein
/// fehlendes Netz darf den Shop nicht leer lassen.
const SHOP_BASE: &str = "https://raw.githubusercontent.com/Borisgamer1/Bamboo-Cosmetics/main/";
/// Spiegel derselben Dateien über jsDelivr; springt ein, wenn GitHub raw
/// blockiert ist oder nicht antwortet.
const SHOP_CDN_BASE: &str = "https://cdn.jsdelivr.net/gh/Borisgamer1/Bamboo-Cosmetics@main/";
/// Zuerst GitHub (immer aktuell), dann der CDN-Spiegel.
const SHOP_CATALOG_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/Borisgamer1/Bamboo-Cosmetics/main/catalog.json",
    "https://cdn.jsdelivr.net/gh/Borisgamer1/Bamboo-Cosmetics@main/catalog.json",
];
const BUNDLED_SHOP_CATALOG: &str = include_str!("../../BambooCosmetics/catalog.json");

/// Der Electron-Vorgänger hat die Pakete hier abgelegt; der Rust-Kern liest
/// denselben Ordner, damit eine bestehende Bibliothek nicht leer wirkt.
fn cosmetics_dir() -> PathBuf {
    let base = config::default_config_dir();
    let parent = base
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| base.clone());
    let legacy = parent.join("bamboo-launcher").join("cosmetics");
    if legacy.is_dir() {
        legacy
    } else {
        base.join("cosmetics")
    }
}

/// Instanzen, die der Nutzer in den Cosmetic-Einstellungen vom automatischen
/// Verteilen der Pakete ausgenommen hat. Gespeichert sind Ordnernamen, damit
/// die Auswahl ein Umbenennen des Anzeigenamens übersteht.
fn cosmetics_excluded_instances() -> Vec<String> {
    read_json(&ui_settings_path())
        .and_then(|settings| {
            settings
                .get("preferences")?
                .get("cosmetics")?
                .get("excludedInstances")?
                .as_array()
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .collect()
                })
        })
        .unwrap_or_default()
}

/// Hält die Cosmetic-Pakete in allen Instanzen aktuell: neue Pakete landen in
/// jeder nicht ausgeschlossenen Instanz, ausgeschlossene verlieren nur ihre
/// unveränderte Kopie.
fn sync_cosmetics_into_instances(root: &Path) -> instances::CosmeticMirrorReport {
    sync_cosmetics_into_instances_matching(root, None)
}

/// `only` verteilt genau eine Datei und meldet auch nur deren Kopien. So kann
/// das Installieren sagen, ob das eben geladene Paket in den Instanzen ankam.
fn sync_cosmetics_into_instances_matching(
    root: &Path,
    only: Option<&str>,
) -> instances::CosmeticMirrorReport {
    let Ok(list) = manager(root).list() else {
        return instances::CosmeticMirrorReport::default();
    };
    let excluded = cosmetics_excluded_instances();
    let library = cosmetics_dir();
    let report = match only {
        Some(file) => instances::mirror_cosmetic_package(&list, &library, &excluded, file),
        None => instances::mirror_cosmetic_packages(&list, &library, &excluded),
    };
    // Die Pakete allein zeigen im Spiel nichts: erst die Cosmetics-Mod liest
    // `bamboo/cosmetics`. Sie gehört deshalb in jede 26.3-Fabric-Instanz, die
    // nicht ausgeschlossen ist – und aus keiner anderen.
    for instance in &list {
        let version_id = instance_version_id(instance).unwrap_or_default();
        let content_root = instance_content_root(root, &instance.dir, &version_id);
        let minecraft = version::resolve_version(&content_root, &version_id)
            .ok()
            .map(|resolved| resolved.minecraft_version);
        let fabric = version_id.to_ascii_lowercase().contains("fabric");
        let excluded_here = excluded
            .iter()
            .any(|name| name.trim().eq_ignore_ascii_case(instance.name.trim()));
        // Die Mod verlangt Fabric API. Ohne die Abhängigkeit würde Fabric den
        // Start mit „missing dependency“ abbrechen – dann lieber gar nicht erst
        // hineinlegen und die Lücke im Doktor melden.
        let wanted = fabric
            && minecraft.as_deref() == Some("26.3")
            && !excluded_here
            && instances::has_fabric_api(&instance.dir);
        instances::sync_cosmetics_mod(&instance.dir, wanted);
    }
    report
}

fn shop_absolute(path: &str) -> String {
    let path = path.trim();
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    format!("{SHOP_BASE}{}", path.trim_start_matches("./"))
}

/// Vorschauen, die im Launcher liegen. Der Katalog nennt fuer einige Pakete
/// keine Grafik; ohne Bild bliebe in der Liste nur ein Slot-Symbol stehen.
fn bundled_preview(id: &str) -> Option<String> {
    const PREVIEWS: &[(&str, &str)] = &[
        ("bamboo-sticks", "./cosmetics/bamboo-sticks.jpg"),
        ("furry-ears", "./cosmetics/furry-ears.jpg"),
        ("furry-tail", "./cosmetics/furry-tail.jpg"),
        ("strohhut", "./cosmetics/strohhut.jpg"),
    ];
    PREVIEWS
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, path)| (*path).to_string())
}

fn shop_items(catalog: &Value) -> Vec<Value> {
    let mut items = Vec::new();
    let Some(entries) = catalog.get("items").and_then(Value::as_array) else {
        return items;
    };
    for entry in entries {
        let Some(id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(file) = entry.get("file").and_then(Value::as_str) else {
            continue;
        };
        let slots: Vec<String> = entry
            .get("slots")
            .and_then(Value::as_array)
            .map(|slots| {
                slots
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|slot| matches!(*slot, "head" | "back" | "cape"))
                    .map(str::to_string)
                    .collect()
            })
            .filter(|slots: &Vec<String>| !slots.is_empty())
            .unwrap_or_else(|| vec!["back".to_string()]);
        items.push(json!({
            "id": id,
            "name": entry.get("name").and_then(Value::as_str).unwrap_or(id),
            "creator": entry.get("creator").and_then(Value::as_str).unwrap_or("Bamboo Launcher"),
            "description": entry.get("description").and_then(Value::as_str).unwrap_or(""),
            "rarity": entry.get("rarity").and_then(Value::as_str).unwrap_or("Common"),
            "slots": slots,
            "file": shop_absolute(file),
            "image": entry
                .get("image")
                .and_then(Value::as_str)
                .map(shop_absolute)
                .or_else(|| bundled_preview(id)),
            "remote": true,
        }));
    }
    items
}

/// Zuletzt erfolgreich geladener Katalog. GitHub-Ausfälle und ein Neustart
/// dürfen den Shop nicht auf den Stand des Launcher-Builds zurückwerfen.
fn shop_cache_path() -> PathBuf {
    cosmetics_dir().join("shop-catalog.json")
}

fn cached_shop_catalog() -> Option<Value> {
    let catalog = read_json(&shop_cache_path())?;
    catalog
        .get("items")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())?;
    Some(catalog)
}

/// Hält Name, Slots und Seltenheit bereits installierter Pakete am Katalog.
/// Die `.cosmiq`-Datei trägt nur die Grafik; ohne diese Auffrischung bliebe
/// eine umbenannte oder neu einsortierte Cosmetic in der Bibliothek veraltet.
fn remember_shop_metadata(items: &[Value]) {
    if items.is_empty() {
        return;
    }
    let dir = cosmetics_dir();
    let mut index = shop_index();
    let mut changed = false;
    for item in items {
        let Some(file) = item
            .get("file")
            .and_then(Value::as_str)
            .and_then(|url| url.rsplit('/').next())
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if !dir.join(file).is_file() {
            continue;
        }
        let entry = json!({
            "name": cosmetic_field(Some(item), "name", file),
            "creator": cosmetic_field(Some(item), "creator", "Bamboo Launcher"),
            "description": cosmetic_field(Some(item), "description", ""),
            "rarity": cosmetic_field(Some(item), "rarity", "Common"),
            "slots": item.get("slots").cloned().unwrap_or_else(|| json!(["back"])),
        });
        if index.get(file) != Some(&entry) {
            index.insert(file.to_string(), entry);
            changed = true;
        }
    }
    if changed {
        write_shop_index(&index);
    }
}

/// Dieselbe Datei über den CDN-Spiegel, falls GitHub raw blockiert ist.
fn shop_url_variants(url: &str) -> Vec<String> {
    let mut urls = vec![url.to_string()];
    if let Some(rest) = url.strip_prefix(SHOP_BASE) {
        urls.push(format!("{SHOP_CDN_BASE}{rest}"));
    }
    urls
}

/// Ein 200er reicht nicht: manche Netze liefern eine HTML-Sperrseite. Erst ein
/// gültiger Cosmiq-Container beendet die Suche, sonst kommt der CDN-Spiegel dran.
fn accepted_shop_package(url: &str, result: Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    match result {
        Ok(bytes) => cosmetics::read_package(&bytes)
            .map(|_| bytes)
            .map_err(|error| format!("{url}: {error}")),
        Err(error) => Err(format!("{url}: {error}")),
    }
}

async fn shop_fetch_package(url: &str) -> Result<Vec<u8>, String> {
    let mut last_error = String::new();
    for candidate in shop_url_variants(url) {
        match accepted_shop_package(&candidate, fetch_bytes(&candidate).await) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// Wie `download_to`, aber über den Shop-Spiegel und erst neben die Datei
/// geschrieben. Ein abgebrochenes Update darf die Bibliotheksfassung nicht
/// zerstören.
async fn download_to_shop(url: &str, dest: &Path) -> Result<u64, String> {
    // Geprüft wird im Spiegel-Loop: eine HTML-Fehlerseite oder ein
    // abgeschnittenes Paket fällt dort durch und der nächste Host kommt dran.
    let bytes = shop_fetch_package(url).await?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = dest.with_extension("cosmiq.part");
    std::fs::write(&temp, &bytes).map_err(|error| error.to_string())?;
    if let Err(error) = std::fs::rename(&temp, dest) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.to_string());
    }
    Ok(bytes.len() as u64)
}

/// Lebendiger Katalog, sonst der zuletzt gespeicherte, sonst der
/// einkompilierte. Ein Ausfall wird immer gemeldet, auch wenn der Shop gefüllt
/// bleibt – sonst sähe niemand, dass neue Pakete fehlen.
/// Ein Katalogabruf kostet bei beiden Hosts zusammen bis zu 20 s. Vorschau und
/// Installieren teilen sich deshalb einen kurzen Speicher-Cache; der Shop
/// selbst fragt weiterhin live, damit der Aktualisieren-Knopf wirkt.
static SHOP_CATALOG_MEMORY: Mutex<Option<(std::time::Instant, Value)>> = Mutex::new(None);
const SHOP_CATALOG_TTL: std::time::Duration = std::time::Duration::from_secs(120);

fn in_memory_shop_catalog() -> Option<Value> {
    let cache = SHOP_CATALOG_MEMORY.lock().ok()?;
    let (at, catalog) = cache.as_ref()?;
    (at.elapsed() < SHOP_CATALOG_TTL).then(|| catalog.clone())
}

fn remember_shop_catalog(catalog: &Value) {
    if let Ok(mut cache) = SHOP_CATALOG_MEMORY.lock() {
        *cache = Some((std::time::Instant::now(), catalog.clone()));
    }
}

async fn shop_catalog_cached() -> Value {
    if let Some(catalog) = in_memory_shop_catalog() {
        return catalog;
    }
    shop_catalog().await
}

async fn shop_catalog() -> Value {
    let bundled = serde_json::from_str::<Value>(BUNDLED_SHOP_CATALOG)
        .unwrap_or_else(|_| json!({"items": []}));
    let client = reqwest::Client::builder()
        .user_agent(format!("BambooLauncher/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let mut failures: Vec<String> = Vec::new();
    for (index, url) in SHOP_CATALOG_URLS.iter().enumerate() {
        let label = if index == 0 { "GitHub" } else { "CDN" };
        match client.get(*url).send().await {
            Ok(response) if response.status().is_success() => {
                match response.json::<Value>().await {
                    Ok(remote)
                        if remote
                            .get("items")
                            .and_then(Value::as_array)
                            .is_some_and(|items| !items.is_empty()) =>
                    {
                        // Der Rohkatalog wird unverändert abgelegt; die
                        // Oberfläche bekommt die aufbereiteten Einträge.
                        // Nur GitHub aktualisiert den Platten-Cache: der
                        // CDN-Spiegel kann Stunden hinterherhinken und darf
                        // einen frischeren Stand nicht überschreiben.
                        if index == 0 {
                            let _ = write_json(&shop_cache_path(), &remote);
                        }
                        let items = shop_items(&remote);
                        remember_shop_metadata(&items);
                        let via = if index == 0 { "github" } else { "cdn" };
                        let catalog = json!({"items": items, "source": "remote", "via": via});
                        remember_shop_catalog(&catalog);
                        return catalog;
                    }
                    Ok(_) => failures.push(format!("{label}: leerer Katalog")),
                    Err(error) => failures.push(format!("{label}: {error}")),
                }
            }
            Ok(response) => failures.push(format!("{label}: HTTP {}", response.status().as_u16())),
            Err(_) => failures.push(format!("{label}: nicht erreichbar")),
        }
    }
    let error = failures.join(" · ");
    if let Some(cached) = cached_shop_catalog() {
        let items = shop_items(&cached);
        remember_shop_metadata(&items);
        let catalog = json!({"items": items, "source": "cache", "error": error});
        remember_shop_catalog(&catalog);
        return catalog;
    }
    let items = shop_items(&bundled);
    remember_shop_metadata(&items);
    let catalog = json!({"items": items, "source": "local", "error": error});
    remember_shop_catalog(&catalog);
    catalog
}

/// Zusatzdaten zu Paketen, die aus dem Shop stammen. Die `.cosmiq`-Datei
/// enthält nur die Grafik; Name, Seltenheit und Slots stehen im Katalog. Ohne
/// diese Notiz zeigte die Bibliothek nach einem Neustart „bird-cape“ statt
/// „Bird Cape“.
fn shop_index_path() -> PathBuf {
    cosmetics_dir().join("shop-index.json")
}

fn shop_index() -> serde_json::Map<String, Value> {
    read_json(&shop_index_path())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn write_shop_index(entries: &serde_json::Map<String, Value>) {
    let _ = std::fs::create_dir_all(cosmetics_dir());
    let _ = write_json(&shop_index_path(), &Value::Object(entries.clone()));
}

fn cosmetic_field(meta: Option<&Value>, key: &str, fallback: &str) -> String {
    meta.and_then(|meta| meta.get(key))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn cosmetics_library() -> Vec<Value> {
    let dir = cosmetics_dir();
    let index = shop_index();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut items: Vec<Value> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("cosmiq"))
        })
        .filter_map(|entry| {
            let path = entry.path();
            let file = path.file_name()?.to_string_lossy().to_string();
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| file.clone());
            let meta = index.get(&file);
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            let valid = std::fs::read(&path)
                .ok()
                .and_then(|bytes| cosmetics::read_package(&bytes).ok())
                .is_some();
            Some(json!({
                "file": file,
                "name": cosmetic_field(meta, "name", &stem),
                "creator": cosmetic_field(meta, "creator", "Bamboo Launcher"),
                "description": cosmetic_field(meta, "description", ""),
                "rarity": cosmetic_field(meta, "rarity", "Common"),
                "slots": meta
                    .and_then(|meta| meta.get("slots"))
                    .cloned()
                    .unwrap_or_else(|| json!(["back"])),
                "bytes": size,
                "valid": valid,
            }))
        })
        .collect();
    items.sort_by(|left, right| {
        left.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(right.get("name").and_then(Value::as_str).unwrap_or(""))
    });
    items
}

#[tauri::command]
pub fn cosmetics_list() -> Value {
    json!(cosmetics_library())
}

#[tauri::command]
pub async fn cosmetics_shop() -> Value {
    shop_catalog().await
}

#[tauri::command]
pub async fn cosmetics_install(data: Option<Value>) -> Result<Value, String> {
    let data = data.unwrap_or_else(|| json!({}));
    let Some(id) = data.get("id").and_then(Value::as_str) else {
        return Err("Kein Shop-Paket ausgewählt.".to_string());
    };
    let catalog = shop_catalog_cached().await;
    let Some(item) = catalog
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
        })
    else {
        return Err(format!("Das Paket '{id}' steht nicht im Shop."));
    };
    let Some(url) = item.get("file").and_then(Value::as_str) else {
        return Err("Das Shop-Paket hat keine Download-Adresse.".to_string());
    };
    let file_name = safe_file_name(
        url.split('/')
            .next_back()
            .ok_or_else(|| "Ungültiger Paketname.".to_string())?,
    )?;
    let dir = cosmetics_dir();
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    // Vor dem Ersetzen: Kopien, die noch zur bisherigen Bibliotheksfassung
    // passen, als Launcher-Kopien übernehmen. Sonst blieben sie nach dem
    // Download für immer auf der alten Fassung.
    let root = load_rust_settings().game_root;
    let _ = sync_cosmetics_into_instances_matching(&root, Some(file_name));
    let destination = dir.join(file_name);
    download_to_shop(url, &destination)
        .await
        .map_err(|error| format!("Download fehlgeschlagen: {error}"))?;

    let mut index = shop_index();
    index.insert(
        file_name.to_string(),
        json!({
            "name": cosmetic_field(Some(item), "name", id),
            "creator": cosmetic_field(Some(item), "creator", "Bamboo Launcher"),
            "description": cosmetic_field(Some(item), "description", ""),
            "rarity": cosmetic_field(Some(item), "rarity", "Common"),
            "slots": item.get("slots").cloned().unwrap_or_else(|| json!(["back"])),
        }),
    );
    write_shop_index(&index);
    let report = sync_cosmetics_into_instances_matching(&root, Some(file_name));
    Ok(json!({
        "items": cosmetics_library(),
        "mirror": {
            "added": report.added,
            "updated": report.updated,
            "removed": report.removed,
            "kept": report.kept,
            "failed": report.failed,
        },
    }))
}

#[tauri::command]
pub fn cosmetics_remove(data: Option<Value>) -> Value {
    let data = data.unwrap_or_else(|| json!({}));
    let Some(file) = data.get("file").and_then(Value::as_str) else {
        return json!(cosmetics_library());
    };
    let Ok(file) = safe_file_name(file) else {
        return json!(cosmetics_library());
    };
    // Inhalt vor dem Löschen merken: nur Kopien mit genau diesem Inhalt werden
    // aus den Instanzen zurückgenommen.
    let content = std::fs::read(cosmetics_dir().join(file)).ok();
    let _ = std::fs::remove_file(cosmetics_dir().join(file));
    if let Some(content) = content {
        let root = load_rust_settings().game_root;
        if let Ok(list) = manager(&root).list() {
            instances::forget_cosmetic_package(&list, file, &content);
        }
    }
    let mut index = shop_index();
    if index.remove(file).is_some() {
        write_shop_index(&index);
    }
    json!(cosmetics_library())
}

/// Geometrie für die 3D-Vorschau: Manifest und bbmodel aus dem Paket.
#[tauri::command]
pub fn cosmetics_preview(data: Option<Value>) -> Result<Value, String> {
    let data = data.unwrap_or_else(|| json!({}));
    let Some(file) = data.get("file").and_then(Value::as_str) else {
        return Err("Kein Cosmetic ausgewählt.".to_string());
    };
    let file = safe_file_name(file)?;
    let bytes = std::fs::read(cosmetics_dir().join(file))
        .map_err(|error| format!("Cosmetic nicht lesbar: {error}"))?;
    let package = cosmetics::read_package(&bytes)?;
    cosmetics::preview(&package, file)
}

/// Fertig geparste Shop-Vorschauen je Download-Adresse. Ein Klick durch den
/// Shop soll nicht jedes Paket erneut laden (je Paket einige hundert KB).
static SHOP_PREVIEWS: Mutex<Option<HashMap<String, Value>>> = Mutex::new(None);

fn cached_shop_preview(url: &str) -> Option<Value> {
    SHOP_PREVIEWS.lock().ok()?.as_ref()?.get(url).cloned()
}

fn cache_shop_preview(url: &str, preview: &Value) {
    if let Ok(mut cache) = SHOP_PREVIEWS.lock() {
        let cache = cache.get_or_insert_with(HashMap::new);
        // shortcut: bei voller Liste fliegt alles raus, statt LRU zu pflegen.
        if cache.len() >= 8 {
            cache.clear();
        }
        cache.insert(url.to_string(), preview.clone());
    }
}

/// Dasselbe für ein Shop-Paket, das noch nicht installiert ist: lokal lesen,
/// sonst für die Vorschau herunterladen (installiert wird es separat).
#[tauri::command]
pub async fn cosmetics_shop_preview(id: Option<String>) -> Result<Value, String> {
    let Some(id) = id.filter(|id| !id.trim().is_empty()) else {
        return Err("Kein Shop-Paket ausgewählt.".to_string());
    };
    let catalog = shop_catalog_cached().await;
    let item = catalog
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
        })
        .cloned()
        .ok_or_else(|| format!("Das Paket '{id}' steht nicht im Shop."))?;
    let Some(url) = item.get("file").and_then(Value::as_str) else {
        return Err("Das Shop-Paket hat keine Download-Adresse.".to_string());
    };
    if let Some(preview) = cached_shop_preview(url) {
        return Ok(preview);
    }
    let file = safe_file_name(
        url.split('/')
            .next_back()
            .ok_or_else(|| "Ungültiger Paketname.".to_string())?,
    )?;
    let bytes = match std::fs::read(cosmetics_dir().join(file)) {
        Ok(bytes) => bytes,
        Err(_) => shop_fetch_package(url).await?,
    };
    let package = cosmetics::read_package(&bytes)?;
    let preview = cosmetics::preview(&package, &id)?;
    cache_shop_preview(url, &preview);
    Ok(preview)
}

// ---------------------------------------------------------------------------
// Dialogs, window and shell
// ---------------------------------------------------------------------------

fn dialog_filters(options: &Value) -> Vec<(String, Vec<String>)> {
    options
        .get("filters")
        .and_then(Value::as_array)
        .map(|filters| {
            filters
                .iter()
                .filter_map(|filter| {
                    let name = filter.get("name").and_then(Value::as_str)?.to_string();
                    let extensions = filter
                        .get("extensions")
                        .and_then(Value::as_array)
                        .map(|values| {
                            values
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    Some((name, extensions))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub async fn show_open_dialog(app: AppHandle, options: Option<Value>) -> Value {
    use tauri_plugin_dialog::DialogExt;
    let options = options.unwrap_or_else(|| json!({}));
    let mut builder = app.dialog().file();
    for (name, extensions) in dialog_filters(&options) {
        let refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
        builder = builder.add_filter(name, &refs);
    }
    if let Some(default_path) = options.get("defaultPath").and_then(Value::as_str) {
        if !default_path.trim().is_empty() {
            builder = builder.set_directory(default_path);
        }
    }

    let properties = options
        .get("properties")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    let multiple = properties.contains(&"multiSelections");

    if properties.contains(&"openDirectory") {
        // Ein Ordner-Dialog ist das Gegenstück zu pick_file; ohne diesen Zweig
        // ließe sich ein Instanzordner gar nicht auswählen.
        let path = builder.blocking_pick_folder();
        json!({
            "canceled": path.is_none(),
            "filePaths": path.map(|path| path.to_string()).into_iter().collect::<Vec<_>>(),
        })
    } else if multiple {
        let files = builder.blocking_pick_files().unwrap_or_default();
        let paths: Vec<String> = files.into_iter().map(|path| path.to_string()).collect();
        json!({"canceled": paths.is_empty(), "filePaths": paths})
    } else {
        match builder.blocking_pick_file() {
            Some(path) => json!({"canceled": false, "filePaths": [path.to_string()]}),
            None => json!({"canceled": true, "filePaths": []}),
        }
    }
}

#[tauri::command]
pub async fn show_save_dialog(app: AppHandle, options: Option<Value>) -> Value {
    use tauri_plugin_dialog::DialogExt;
    let options = options.unwrap_or_else(|| json!({}));
    let mut builder = app.dialog().file();
    for (name, extensions) in dialog_filters(&options) {
        let refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
        builder = builder.add_filter(name, &refs);
    }
    if let Some(default_path) = options.get("defaultPath").and_then(Value::as_str) {
        if !default_path.trim().is_empty() {
            builder = builder.set_file_name(default_path);
        }
    }
    match builder.blocking_save_file() {
        Some(path) => json!({"canceled": false, "filePath": path.to_string()}),
        None => json!({"canceled": true}),
    }
}

/// Obergrenze für ein Bild, das als Data-URL in die Oberfläche wandert.
/// Screenshots und Instanzbilder liegen weit darunter; ein versehentlich
/// gewählter Ordner soll den Webview nicht fluten.
const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Liest eine Bilddatei als Data-URL. Die Oberfläche zeigt Instanzbilder und
/// Screenshots damit an; ohne diesen Befehl blieb „Bild ändern“ wirkungslos.
#[tauri::command]
pub fn read_image_file(file_path: String) -> Option<String> {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;

    let path = Path::new(&file_path);
    if !path.is_file() {
        return None;
    }
    let mime = image_mime(path)?;
    if std::fs::metadata(path).ok()?.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[tauri::command]
pub fn open_external(url: String) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    auth::open_browser(&url).is_ok()
}

#[tauri::command]
pub fn get_icon(name: String) -> Option<String> {
    let _ = name;
    None
}

#[tauri::command]
pub fn minimize_window(window: WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
pub fn maximize_window(window: WebviewWindow) {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    } else {
        let _ = window.maximize();
    }
}

#[tauri::command]
pub fn is_maximized_window(window: WebviewWindow) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
pub fn focus_window(window: WebviewWindow) {
    let _ = window.set_focus();
}

#[tauri::command]
pub fn close_window(window: WebviewWindow, state: State<'_, LauncherState>) {
    state.mark_closing();
    let _ = window.close();
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn reads_images_as_data_urls_and_rejects_other_files() {
        let dir = std::env::temp_dir().join(format!(
            "bamboo-image-{}-{}",
            std::process::id(),
            token_store::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // Groß geschriebene Endungen gelten genauso wie kleine.
        let png = dir.join("cover.PNG");
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        let data_url = read_image_file(png.to_string_lossy().to_string()).unwrap();
        assert!(data_url.starts_with("data:image/png;base64,iVBO"));

        // Keine Bilddatei, kein Bild.
        let text = dir.join("note.txt");
        std::fs::write(&text, b"hallo").unwrap();
        assert!(read_image_file(text.to_string_lossy().to_string()).is_none());
        assert!(read_image_file(dir.join("fehlt.png").to_string_lossy().to_string()).is_none());

        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod content_tests {
    use super::*;

    #[test]
    fn loader_ids_yield_surface_name_and_real_loader_version() {
        assert_eq!(loader_slug(Loader::NeoForge), "Neoforge");
        assert_eq!(
            loader_version_from_id(Loader::Fabric, "fabric-loader-0.16.10-1.20.1"),
            "0.16.10"
        );
        assert_eq!(
            loader_version_from_id(Loader::Quilt, "quilt-loader-0.26.0-1.20.1"),
            "0.26.0"
        );
        assert_eq!(
            loader_version_from_id(Loader::Forge, "1.20.1-forge-47.2.0"),
            "47.2.0"
        );
        assert_eq!(
            loader_version_from_id(Loader::NeoForge, "neoforge-21.1.77"),
            "21.1.77"
        );
        assert_eq!(
            loader_version_from_id(Loader::Fabric, "1.20.1"),
            "",
            "eine unpassende ID darf nicht die Minecraft-Version als Loader-Version ausgeben"
        );
    }

    #[test]
    fn instance_content_reads_the_instance_folder() {
        let dir = std::env::temp_dir().join(format!(
            "bamboo-content-{}-{}",
            std::process::id(),
            token_store::now_ms()
        ));
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        std::fs::write(dir.join("mods/lokal.jar"), b"kein zip").unwrap();

        let instance = instances::Instance {
            name: "Test".to_string(),
            dir: dir.clone(),
            version_id: None,
        };

        // Der Inhalt kommt aus dem Instanzordner, nicht aus der geteilten
        // Spielwurzel – dort liegen nur Versionen, Libraries und Assets.
        let (content, mods, source) = instance_content(&instance);
        assert_eq!(mods, 1, "Mod im Instanzordner wurde nicht gezählt");
        assert!(source.is_none());
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["fileName"], json!("lokal.jar"));

        let profile = instance_profile(&dir, &instance);
        assert_eq!(profile["mods"], json!(1));
        assert_eq!(profile["content"][0]["fileName"], json!("lokal.jar"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn content_kind_maps_every_spelling_to_the_folder() {
        assert_eq!(content_kind("mod"), "mods");
        assert_eq!(content_kind("mods"), "mods");
        assert_eq!(content_kind("shader"), "shaderpacks");
        assert_eq!(content_kind("shaderpacks"), "shaderpacks");
        assert_eq!(content_kind("resourcepack"), "resourcepacks");
        assert_eq!(content_kind("datapack"), "datapacks");
        assert_eq!(content_kind("world"), "saves");
        assert_eq!(content_kind("unbekannt"), "mods");
    }

    #[test]
    fn identified_data_survives_in_the_instance_content_list() {
        let dir = tempfile::tempdir().unwrap();
        let instance_dir = dir.path();
        std::fs::create_dir_all(instance_dir.join("mods")).unwrap();
        let file = instance_dir.join("mods/sodium-0.6.9.jar");
        std::fs::write(&file, b"kein zip").unwrap();
        let (size, modified) = file_size_and_mtime(&file);
        let mut identities = mods::cache::IdentityCache::load(instance_dir);
        identities.insert(
            "mods/sodium-0.6.9.jar".to_string(),
            size,
            modified,
            mods::identify::Identified {
                source: "modrinth".to_string(),
                project_id: "AANobbMI".to_string(),
                slug: "sodium".to_string(),
                name: "Sodium".to_string(),
                icon_url: "https://cdn.modrinth.com/sodium.png".to_string(),
                version_number: "0.6.9".to_string(),
            },
        );
        identities.save(instance_dir);

        // Kein Bestandseintrag: Name, Icon, Slug, Quelle und Version kommen
        // allein aus der Erkennung und müssen einen Neustart überleben.
        let (content, mods) = disk_content(instance_dir, None);
        assert_eq!(mods, 1);
        assert_eq!(content[0]["name"], json!("Sodium"));
        assert_eq!(content[0]["slug"], json!("sodium"));
        assert_eq!(
            content[0]["iconUrl"],
            json!("https://cdn.modrinth.com/sodium.png")
        );
        assert_eq!(content[0]["projectId"], json!("AANobbMI"));
        assert_eq!(content[0]["source"], json!("modrinth"));
        assert_eq!(content[0]["versionNumber"], json!("0.6.9"));

        // Alte Bestände trugen den Dateinamen als Version ein; die erkannte
        // Version muss ihn ersetzen, sonst stünde für immer der Dateiname in
        // der Liste.
        let mut ledger = mods::ModLedger::default();
        ledger.upsert(mods::ModRecord {
            file_name: "sodium-0.6.9.jar".to_string(),
            source: mods::ModSource::Modrinth,
            project_id: "AANobbMI".to_string(),
            version_id: "abc".to_string(),
            version_number: "sodium-0.6.9.jar".to_string(),
            installed_at: 0,
            required_by: Vec::new(),
        });
        let (content, _) = disk_content(instance_dir, Some(&ledger));
        assert_eq!(content[0]["versionNumber"], json!("0.6.9"));
        assert_eq!(content[0]["projectId"], json!("AANobbMI"));
    }

    #[test]
    fn a_rewritten_file_is_recognized_again() {
        let dir = tempfile::tempdir().unwrap();
        let instance_dir = dir.path();
        std::fs::create_dir_all(instance_dir.join("mods")).unwrap();
        let file = instance_dir.join("mods/sodium.jar");
        std::fs::write(&file, b"kein zip").unwrap();
        let (size, modified) = file_size_and_mtime(&file);
        let mut identities = mods::cache::IdentityCache::load(instance_dir);
        identities.insert(
            "mods/sodium.jar".to_string(),
            size,
            // Ein anderer Stempel steht für einen neu geschriebenen Jar mit
            // gleicher Größe (Repacker, Kopierer).
            modified.wrapping_add(1),
            mods::identify::Identified {
                source: "modrinth".to_string(),
                project_id: "AANobbMI".to_string(),
                slug: "sodium".to_string(),
                name: "Sodium".to_string(),
                icon_url: "https://cdn.modrinth.com/sodium.png".to_string(),
                version_number: "0.6.9".to_string(),
            },
        );
        identities.save(instance_dir);

        // Name und Icon bleiben sichtbar, aber ohne Projekt und Slug, damit
        // die Erkennung genau einmal neu läuft und den neuen Stempel schreibt.
        let (content, mods) = disk_content(instance_dir, None);
        assert_eq!(mods, 1);
        assert_eq!(content[0]["name"], json!("Sodium"));
        assert_eq!(
            content[0]["iconUrl"],
            json!("https://cdn.modrinth.com/sodium.png")
        );
        assert!(content[0].get("slug").is_none());
        assert!(content[0].get("projectId").is_none());
    }

    #[test]
    fn toggling_renames_the_file_and_keeps_the_identity() {
        let dir = tempfile::tempdir().unwrap();
        let instance_dir = dir.path();
        std::fs::create_dir_all(instance_dir.join("mods")).unwrap();
        let file = instance_dir.join("mods/sodium.jar");
        std::fs::write(&file, b"kein zip").unwrap();
        let (size, modified) = file_size_and_mtime(&file);
        let mut identities = mods::cache::IdentityCache::load(instance_dir);
        identities.insert(
            "mods/sodium.jar".to_string(),
            size,
            modified,
            mods::identify::Identified {
                source: "modrinth".to_string(),
                project_id: "AANobbMI".to_string(),
                slug: "sodium".to_string(),
                name: "Sodium".to_string(),
                icon_url: String::new(),
                version_number: "0.6.9".to_string(),
            },
        );
        identities.save(instance_dir);

        // Ausschalten: der Loader sieht nur noch `sodium.jar.disabled`.
        let disabled = toggle_content_file(instance_dir, "mods", "sodium.jar", false).unwrap();
        assert_eq!(disabled, "sodium.jar.disabled");
        assert!(!instance_dir.join("mods/sodium.jar").exists());
        assert!(instance_dir.join("mods/sodium.jar.disabled").is_file());
        let cache = mods::cache::IdentityCache::load(instance_dir);
        assert!(
            cache
                .get("mods/sodium.jar.disabled", size, modified)
                .is_some(),
            "Name und Icon müssen den Schalter überleben"
        );

        // Einschalten: der Dateiname und der Cache-Eintrag kommen zurück.
        let enabled =
            toggle_content_file(instance_dir, "mods", "sodium.jar.disabled", true).unwrap();
        assert_eq!(enabled, "sodium.jar");
        assert!(instance_dir.join("mods/sodium.jar").is_file());
        assert!(!instance_dir.join("mods/sodium.jar.disabled").exists());
        let cache = mods::cache::IdentityCache::load(instance_dir);
        assert!(cache.get("mods/sodium.jar", size, modified).is_some());
    }

    #[test]
    fn an_html_body_is_rejected_and_a_real_package_is_accepted() {
        let blocked = accepted_shop_package(
            "https://raw.githubusercontent.com/x/packages/bird-cape.cosmiq",
            Ok(b"<html>blocked</html>".to_vec()),
        );
        assert!(blocked.is_err());

        let package = include_bytes!("../../BambooCosmetics/packages/bird-cape.cosmiq").to_vec();
        assert!(
            accepted_shop_package("https://cdn.jsdelivr.net/x/bird-cape.cosmiq", Ok(package))
                .is_ok()
        );
    }

    #[test]
    fn shop_files_get_a_cdn_fallback_and_other_urls_stay_alone() {
        let urls = shop_url_variants(
            "https://raw.githubusercontent.com/Borisgamer1/Bamboo-Cosmetics/main/packages/bird-cape.cosmiq",
        );
        assert_eq!(urls.len(), 2);
        assert_eq!(
            urls[1],
            "https://cdn.jsdelivr.net/gh/Borisgamer1/Bamboo-Cosmetics@main/packages/bird-cape.cosmiq"
        );
        assert_eq!(
            shop_url_variants("https://example.com/a.cosmiq"),
            vec!["https://example.com/a.cosmiq".to_string()]
        );
    }

    #[test]
    fn folder_names_cannot_escape_the_instance_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Ein roher Payload-Name wurde früher ungeprüft zu einem Pfad unter
        // `instances/`; `..\..` zeigte damit auf den ganzen Datenträger.
        for folder in ["..\\..\\Windows", "../escape", "C:\\Windows", "", "CON"] {
            assert!(
                instance_dir_or(root, folder).is_err(),
                "'{folder}' hätte abgelehnt werden müssen"
            );
        }

        let valid = instance_dir_or(root, "Meine Welt").unwrap();
        assert_eq!(valid, root.join("instances").join("Meine Welt"));
    }

    #[test]
    fn creation_uses_the_validated_folder_and_keeps_the_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let manager = InstanceManager::new(dir.path().join("instances"));

        // Zweite Instanz mit gleichem Anzeigenamen: der Ordner kommt aus der
        // Oberfläche (`survival-2`), nicht aus dem Namen – sonst scheiterte
        // das Anlegen an “existiert bereits”.
        let first = create_instance_in(&manager, "survival", "Survival", "1.21").unwrap();
        let second = create_instance_in(&manager, "survival-2", "Survival", "1.21").unwrap();
        assert_eq!(first.dir, dir.path().join("instances").join("survival"));
        assert_eq!(second.name, "survival-2");
        assert_eq!(
            read_json(&second.dir.join("instance.json")).unwrap()["name"],
            json!("Survival")
        );

        // Ein Anzeigename mit verbotenen Zeichen darf nie zum Ordner werden.
        assert!(create_instance_in(&manager, "a:b", "a:b", "1.21").is_err());
    }

    #[test]
    #[ignore = "Timing-Messung; nicht Teil des normalen Testlaufs"]
    fn measures_the_mod_metadata_cache() {
        use std::io::Write;

        let dir = tempfile::tempdir().expect("tempdir");
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        // 200 Mods mit je 60 Einträgen: realistischer als eine JAR mit einem
        // einzigen Eintrag, weil das Öffnen die zentrale Zip-Liste liest.
        for index in 0..200 {
            let file = std::fs::File::create(mods.join(format!("mod{index}.jar"))).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("fabric.mod.json", options).unwrap();
            write!(
                zip,
                r#"{{"id":"mod{index}","name":"Mod {index}","version":"1.0.{index}"}}"#
            )
            .unwrap();
            for asset in 0..60 {
                zip.start_file(format!("assets/mod{index}/file{asset}.txt"), options)
                    .unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
        }

        // Kalt = ohne Cache (altes Verhalten), warm = mit Cache (neu).
        let cold_start = std::time::Instant::now();
        let (cold_items, cold_mods) = disk_content(dir.path(), None);
        let cold = cold_start.elapsed();
        let warm_start = std::time::Instant::now();
        let (warm_items, warm_mods) = disk_content(dir.path(), None);
        let warm = warm_start.elapsed();

        eprintln!("200 Mods (je 60 Zip-Einträge): kalt {cold:?}, warm {warm:?}");
        assert_eq!((cold_mods, warm_mods), (200, 200));
        assert_eq!(cold_items, warm_items);
        assert!(
            warm < cold,
            "Cache war nicht schneller: kalt {cold:?}, warm {warm:?}"
        );
    }
}
