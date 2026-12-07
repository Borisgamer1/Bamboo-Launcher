//! Sitzungsspeicher: Microsoft- und Minecraft-Tokens liegen im Anmeldedaten-
//! Speicher des Systems (Windows Credential Manager, Secret Service unter
//! Linux) – nie in den Einstellungen.
//!
//! Unter macOS kommt der Schlüsselbund bewusst nicht zum Einsatz: Ohne
//! Signatur und Notarisierung fragt macOS bei jedem Zugriff nach der Erlaubnis,
//! und der Dialog kehrt bei jedem Start wieder. Dort liegt die Sitzung
//! stattdessen in einer Datei, die nur der angemeldete Benutzer lesen darf.
//!
//! Unter Windows nimmt der Credential Manager pro Eintrag höchstens 2560 Byte
//! UTF-16 auf, also 1280 Zeichen. Ein Token-Satz ist deutlich größer, deshalb
//! wird das JSON in Stücke von [`CHUNK_CHARS`] Zeichen zerlegt und auf
//! nummerierte Einträge verteilt. Ein Manifest-Eintrag nennt Generation und
//! Anzahl der Teile. Jeder Schreibvorgang legt seinen Stand in eigenen
//! Einträgen an und schaltet erst danach das Manifest um: Bricht er vorher ab,
//! bleibt der vorige Stand vollständig lesbar. Reste einer abgebrochenen
//! Generation räumt der nächste Schreibvorgang weg.

use crate::auth::{AuthError, LoginOutcome, MicrosoftAuth};
use crate::launcher::{Account, UserType};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Dienstname, unter dem der Launcher im Anmeldedaten-Speicher auftaucht.
pub const KEYRING_SERVICE: &str = "bamboo-launcher";
/// Name des Manifest-Eintrags; die Teile heißen `microsoft-session.0` usw.
pub const KEYRING_ENTRY: &str = "microsoft-session";

/// Höchstzahl Zeichen pro Credential-Eintrag. 1000 Zeichen sind auch mit
/// Nicht-ASCII (2000 Byte UTF-16) sicher unter dem Plattformlimit von 2560.
pub const CHUNK_CHARS: usize = 1000;
/// Obergrenze, damit ein beschädigtes Manifest keine endlose Schleife auslöst.
pub const MAX_CHUNKS: usize = 32;
/// Tokens werden erneuert, bevor sie ablaufen – Uhren driften.
pub const EXPIRY_MARGIN_MS: u64 = 60_000;

const MANIFEST_PREFIX: &str = "bamboo-session-v1:";

// ---------------------------------------------------------------------------
// Fehler
// ---------------------------------------------------------------------------

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("Sitzungsspeicher: {0}")]
    Backend(String),

    #[error("Der Anmeldedaten-Speicher ist nicht verfügbar: {0}")]
    Unavailable(String),

    #[error("Die gespeicherte Sitzung ist beschädigt: {0}")]
    Corrupt(String),

    #[error("Die gespeicherte Sitzung ist ungültig: {0}")]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Auth(#[from] AuthError),
}

pub type Result<T> = std::result::Result<T, SessionError>;

// ---------------------------------------------------------------------------
// Datenmodell
// ---------------------------------------------------------------------------

/// Alles, was ein Neustart braucht, um ohne Browser weiterzuspielen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSession {
    pub username: String,
    pub uuid: String,
    pub minecraft_access_token: String,
    /// Ablaufzeitpunkt als Unix-Millisekunden.
    pub minecraft_expires_at: u64,
    #[serde(default)]
    pub microsoft_access_token: String,
    #[serde(default)]
    pub microsoft_refresh_token: Option<String>,
    #[serde(default)]
    pub microsoft_expires_at: u64,
}

impl StoredSession {
    pub fn from_outcome(outcome: &LoginOutcome) -> Self {
        Self {
            username: outcome.minecraft.profile.name.clone(),
            uuid: outcome.minecraft.profile.id.clone(),
            minecraft_access_token: outcome.minecraft.access_token.clone(),
            minecraft_expires_at: outcome.minecraft.expires_at,
            microsoft_access_token: outcome.microsoft.access_token.clone(),
            microsoft_refresh_token: outcome.microsoft.refresh_token.clone(),
            microsoft_expires_at: outcome.microsoft.expires_at,
        }
    }

    /// Spielbereites Konto für den Startbefehl.
    pub fn account(&self) -> Account {
        Account {
            username: self.username.clone(),
            uuid: self.uuid.clone(),
            access_token: self.minecraft_access_token.clone(),
            user_type: UserType::Msa,
        }
    }

    /// Reicht der Minecraft-Token noch, um sofort zu starten?
    pub fn tokens_valid(&self, now: u64) -> bool {
        self.minecraft_expires_at > now.saturating_add(EXPIRY_MARGIN_MS)
    }

    pub fn refresh_token(&self) -> Option<&str> {
        self.microsoft_refresh_token
            .as_deref()
            .filter(|token| !token.is_empty())
    }
}

/// Alle verbundenen Konten in einem Credential-Eintrag. Der Launcher kann so
/// mehrere Microsoft-Konten halten, ohne die 2560-Byte-Grenze je Eintrag zu
/// sprengen: das aktive Konto steht zusätzlich in `active`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountBook {
    #[serde(default = "book_version")]
    pub version: u32,
    /// UUID des aktiven Kontos.
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub accounts: Vec<StoredSession>,
}

fn book_version() -> u32 {
    2
}

impl Default for AccountBook {
    fn default() -> Self {
        Self {
            version: book_version(),
            active: None,
            accounts: Vec::new(),
        }
    }
}

impl AccountBook {
    /// Liest das neue Format oder ein einzelnes Konto aus der Zeit davor.
    /// Eine alte Sitzung wird dabei nicht verworfen, sondern zum ersten Konto.
    pub fn from_json(raw: &str) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_str(raw)?;
        if value.get("accounts").is_some() {
            return Ok(serde_json::from_value(value)?);
        }
        let session: StoredSession = serde_json::from_value(value)?;
        Ok(Self {
            active: Some(session.uuid.clone()),
            accounts: vec![session],
            ..Self::default()
        })
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// Fügt ein Konto hinzu oder ersetzt seine Tokens und macht es aktiv.
    pub fn upsert(&mut self, session: StoredSession) {
        let uuid = session.uuid.clone();
        match self
            .accounts
            .iter_mut()
            .find(|account| account.uuid.eq_ignore_ascii_case(&uuid))
        {
            Some(existing) => *existing = session,
            None => self.accounts.push(session),
        }
        self.active = Some(uuid);
    }

    pub fn replace(&mut self, session: StoredSession) {
        let uuid = session.uuid.clone();
        if let Some(existing) = self
            .accounts
            .iter_mut()
            .find(|account| account.uuid.eq_ignore_ascii_case(&uuid))
        {
            *existing = session;
        } else {
            self.accounts.push(session);
        }
    }

    pub fn active_account(&self) -> Option<&StoredSession> {
        match &self.active {
            Some(id) => self
                .accounts
                .iter()
                .find(|account| account.uuid.eq_ignore_ascii_case(id)),
            None => self.accounts.first(),
        }
    }

    pub fn has_account(&self, id: &str) -> bool {
        self.accounts
            .iter()
            .any(|account| account.uuid.eq_ignore_ascii_case(id))
    }

    /// Setzt das aktive Konto; ohne Treffer bleibt die Auswahl unverändert.
    pub fn select(&mut self, id: &str) -> bool {
        if !self.has_account(id) {
            return false;
        }
        self.active = Some(
            self.accounts
                .iter()
                .find(|account| account.uuid.eq_ignore_ascii_case(id))
                .map(|account| account.uuid.clone())
                .unwrap_or_else(|| id.to_string()),
        );
        true
    }

    /// Entfernt ein Konto. War es aktiv, übernimmt das nächste; leer heißt
    /// abgemeldet.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.accounts.len();
        self.accounts
            .retain(|account| !account.uuid.eq_ignore_ascii_case(id));
        if self.accounts.len() == before {
            return false;
        }
        let active_removed = self
            .active
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(id));
        if active_removed || self.active.is_none() {
            self.active = self.accounts.first().map(|account| account.uuid.clone());
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// „in 42 Minuten“ statt eines rohen Zeitstempels für die CLI.
pub fn describe_expiry(expires_at: u64, now: u64) -> String {
    if expires_at <= now {
        return "abgelaufen".to_string();
    }
    let seconds = (expires_at - now) / 1000;
    match seconds {
        0..=59 => format!("noch {seconds} Sekunden gültig"),
        60..=3599 => format!("noch {} Minuten gültig", seconds / 60),
        3600..=86_399 => format!("noch {} Stunden gültig", seconds / 3600),
        _ => format!("noch {} Tagen gültig", seconds / 86_400),
    }
}

// ---------------------------------------------------------------------------
// Ablage-Schnittstelle
// ---------------------------------------------------------------------------

/// Trennt die Sitzungslogik von der Plattform, damit Tests ohne echten
/// Credential Manager laufen können.
pub trait SecretStore: Send + Sync {
    fn write(&self, secret: &str) -> Result<()>;
    fn read(&self) -> Result<Option<String>>;
    fn erase(&self) -> Result<()>;
}

/// In-Memory-Ablage für Tests und für den Fall, dass der Store fehlt.
#[derive(Debug, Default)]
pub struct MemoryStore {
    secret: std::sync::Mutex<Option<String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.secret
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl SecretStore for MemoryStore {
    fn write(&self, secret: &str) -> Result<()> {
        *self.guard() = Some(secret.to_string());
        Ok(())
    }

    fn read(&self) -> Result<Option<String>> {
        Ok(self.guard().clone())
    }

    fn erase(&self) -> Result<()> {
        *self.guard() = None;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Anmeldedaten-Speicher des Systems
// ---------------------------------------------------------------------------

/// Zerlegt ein Secret in Credential-Store-taugliche Stücke.
fn split_secret(secret: &str) -> Vec<String> {
    let chars: Vec<char> = secret.chars().collect();
    chars
        .chunks(CHUNK_CHARS)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

/// Ein Manifest nennt Generation und Anzahl der Teile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Manifest {
    /// 0 steht für das alte Format ohne Generation.
    generation: u32,
    count: usize,
}

fn manifest_for(generation: u32, count: usize) -> String {
    format!("{MANIFEST_PREFIX}{generation}:{count}")
}

/// Liest das alte Format (`…v1:3`) und das neue (`…v1:2:3`).
fn parse_manifest(raw: &str) -> Option<Manifest> {
    let rest = raw.trim().strip_prefix(MANIFEST_PREFIX)?;
    let (generation, count) = match rest.split_once(':') {
        Some((generation, count)) => (generation.parse().ok()?, count),
        None => (0, rest),
    };
    let count = count.parse::<usize>().ok()?;
    (1..=MAX_CHUNKS)
        .contains(&count)
        .then_some(Manifest { generation, count })
}

/// Name eines Teils. Generation 0 ist der Altbestand ohne Generation.
fn chunk_name(entry: &str, generation: u32, index: usize) -> String {
    if generation == 0 {
        format!("{entry}.{index}")
    } else {
        format!("{entry}.{generation}.{index}")
    }
}

/// Einzelne Einträge einer Ablage; vom Keyring und von Tests umgesetzt.
trait CredentialEntries {
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    /// Löscht den Eintrag und meldet, ob er existierte.
    fn remove(&self, name: &str) -> Result<bool>;
}

fn read_manifest(entries: &dyn CredentialEntries, entry: &str) -> Result<Option<Manifest>> {
    let Some(raw) = entries.get(entry)? else {
        return Ok(None);
    };
    parse_manifest(&raw).map(Some).ok_or_else(|| {
        SessionError::Corrupt(format!("Unbekanntes Manifest im Credential Store: {raw}"))
    })
}

/// Löscht alle Teile einer Generation.
///
/// Bewusst ohne Abbruch beim ersten fehlenden Teil: Ein abgebrochener
/// Schreibvorgang hinterlässt Lücken, und genau die sollen nicht dauerhaft im
/// Credential Store liegen bleiben. Die Obergrenze `MAX_CHUNKS` hält den
/// Aufwand begrenzt.
fn clear_generation(entries: &dyn CredentialEntries, entry: &str, generation: u32) -> Result<()> {
    for index in 0..MAX_CHUNKS {
        entries.remove(&chunk_name(entry, generation, index))?;
    }
    Ok(())
}

/// Schreibt ein Secret atomar.
///
/// Der neue Stand bekommt eigene Einträge; erst das Manifest macht ihn
/// sichtbar, danach fällt der alte Stand weg. Bricht der Vorgang vorher ab,
/// bleibt die alte Sitzung vollständig lesbar – früher waren in diesem Moment
/// alle Konten weg. Die Zielgeneration wird vorher geleert, damit Reste eines
/// abgebrochenen Versuchs nicht neben dem neuen Stand stehen bleiben.
fn write_secret(entries: &dyn CredentialEntries, entry: &str, secret: &str) -> Result<()> {
    let chunks = split_secret(secret);
    if chunks.is_empty() {
        return Err(SessionError::Corrupt(
            "Eine leere Sitzung wird nicht gespeichert.".to_string(),
        ));
    }
    if chunks.len() > MAX_CHUNKS {
        return Err(SessionError::Corrupt(format!(
            "Sitzung ist mit {} Zeichen zu groß für den Credential Store.",
            secret.chars().count()
        )));
    }

    // Ein unlesbares Manifest ist kein Grund, das Speichern zu verweigern.
    let previous = read_manifest(entries, entry).ok().flatten();
    let generation = previous.map_or(1, |manifest| manifest.generation.wrapping_add(1).max(1));

    clear_generation(entries, entry, generation)?;
    for (index, chunk) in chunks.iter().enumerate() {
        if let Err(error) = entries.set(&chunk_name(entry, generation, index), chunk) {
            let _ = clear_generation(entries, entry, generation);
            return Err(error);
        }
    }
    // Das Manifest ist die Marke für „vollständig geschrieben“.
    entries.set(entry, &manifest_for(generation, chunks.len()))?;
    // Erst jetzt darf der alte Stand verschwinden. Ein Fehler dabei ist
    // folgenlos, denn der neue Stand steht bereits.
    if let Some(previous) = previous {
        let _ = clear_generation(entries, entry, previous.generation);
    }
    Ok(())
}

fn read_secret(entries: &dyn CredentialEntries, entry: &str) -> Result<Option<String>> {
    let Some(manifest) = read_manifest(entries, entry)? else {
        return Ok(None);
    };
    let mut secret = String::new();
    for index in 0..manifest.count {
        match entries.get(&chunk_name(entry, manifest.generation, index))? {
            Some(chunk) => secret.push_str(&chunk),
            None => {
                return Err(SessionError::Corrupt(format!(
                    "Sitzungsteil {index} von {} fehlt im Credential Store.",
                    manifest.count
                )))
            }
        }
    }
    Ok(Some(secret))
}

fn erase_secret(entries: &dyn CredentialEntries, entry: &str) -> Result<()> {
    let manifest = read_manifest(entries, entry).ok().flatten();
    entries.remove(entry)?;
    if let Some(manifest) = manifest {
        clear_generation(entries, entry, manifest.generation)?;
    }
    // Altbestand aus der Zeit vor den Generationen.
    clear_generation(entries, entry, 0)
}

/// Speichert Secrets im Anmeldedaten-Speicher des Systems.
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
    entry: String,
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyringStore {
    pub fn new() -> Self {
        Self {
            service: KEYRING_SERVICE.to_string(),
            entry: KEYRING_ENTRY.to_string(),
        }
    }

    /// Eigener Dienstname für Tests, damit echte Sitzungen unangetastet bleiben.
    pub fn with_names(service: impl Into<String>, entry: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            entry: entry.into(),
        }
    }

    fn keyring_entry(&self, name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, name).map_err(|error| match error {
            keyring::Error::NoDefaultStore => SessionError::Unavailable(
                "Der Anmeldedaten-Speicher des Systems ist nicht verfügbar.".to_string(),
            ),
            other => SessionError::Backend(other.to_string()),
        })
    }

    /// Zahl der zusammenhängend vorhandenen Teile – für Diagnose und Tests.
    pub fn stored_chunks(&self) -> Result<usize> {
        let Some(manifest) = read_manifest(self, &self.entry)? else {
            return Ok(0);
        };
        let mut count = 0;
        for index in 0..manifest.count {
            let name = chunk_name(&self.entry, manifest.generation, index);
            if self.get(&name)?.is_none() {
                break;
            }
            count += 1;
        }
        Ok(count)
    }
}

impl CredentialEntries for KeyringStore {
    fn get(&self, name: &str) -> Result<Option<String>> {
        match self.keyring_entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(SessionError::Backend(error.to_string())),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<()> {
        self.keyring_entry(name)?
            .set_password(value)
            .map_err(|error| match error {
                keyring::Error::TooLong(field, limit) => SessionError::Backend(format!(
                    "Eintrag ist zu lang für den Credential Store ({field}, Limit {limit} Byte)."
                )),
                other => SessionError::Backend(other.to_string()),
            })
    }

    fn remove(&self, name: &str) -> Result<bool> {
        match self.keyring_entry(name)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(error) => Err(SessionError::Backend(error.to_string())),
        }
    }
}

impl SecretStore for KeyringStore {
    fn write(&self, secret: &str) -> Result<()> {
        write_secret(self, &self.entry, secret)
    }

    fn read(&self) -> Result<Option<String>> {
        read_secret(self, &self.entry)
    }

    fn erase(&self) -> Result<()> {
        erase_secret(self, &self.entry)
    }
}

// ---------------------------------------------------------------------------
// Sitzungsdatei (macOS)
// ---------------------------------------------------------------------------

fn file_error(error: std::io::Error) -> SessionError {
    SessionError::Backend(format!("Sitzungsdatei: {error}"))
}

/// Schreibt eine Datei so, dass nur ihr Besitzer sie lesen kann.
///
/// `mode` wirkt bei `OpenOptions` nur, wenn die Datei neu entsteht. Deshalb
/// setzt ein zweiter Schritt die Rechte auch bei einer vorhandenen Datei – ein
/// Rest eines abgebrochenen Schreibvorgangs darf nicht offen liegen bleiben.
fn write_private(path: &Path, secret: &str) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(file_error)?;
    file.write_all(secret.as_bytes()).map_err(file_error)?;
    file.sync_all().map_err(file_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(file_error)?;
    }
    Ok(())
}

/// Sitzung in einer Datei im Launcher-Ordner.
///
/// macOS fragt für jeden Schlüsselbund-Zugriff nach der Erlaubnis, solange die
/// App nicht signiert und notarisiert ist. Der Dialog lässt sich nicht dauerhaft
/// bestätigen und kommt bei jedem Start wieder – für eine Anmeldung, die ohne
/// ihn funktioniert, ist das der falsche Ort. Die Datei gehört dem angemeldeten
/// Benutzer und ist auf `0600` gesetzt, also für andere Konten nicht lesbar.
#[derive(Debug, Clone)]
pub struct FileStore {
    path: PathBuf,
}

impl Default for FileStore {
    fn default() -> Self {
        Self::new()
    }
}

impl FileStore {
    pub fn new() -> Self {
        Self {
            path: crate::config::default_config_dir().join("session.json"),
        }
    }

    /// Eigener Pfad für Tests.
    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl SecretStore for FileStore {
    fn write(&self, secret: &str) -> Result<()> {
        let Some(parent) = self.path.parent() else {
            return Err(SessionError::Backend(
                "Sitzungsdatei ohne Ordner".to_string(),
            ));
        };
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(file_error)?;
        }
        // Erst vollständig in eine Nachbardatei, dann umbenennen: Ein Absturz
        // mittendrin darf keine halbe Sitzung hinterlassen.
        let temp = self.path.with_extension("json.tmp");
        write_private(&temp, secret)?;
        std::fs::rename(&temp, &self.path).map_err(file_error)?;
        Ok(())
    }

    fn read(&self) -> Result<Option<String>> {
        match std::fs::read_to_string(&self.path) {
            Ok(secret) if secret.is_empty() => Ok(None),
            Ok(secret) => Ok(Some(secret)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(file_error(error)),
        }
    }

    fn erase(&self) -> Result<()> {
        // Ein abgebrochener Schreibvorgang kann die Nachbardatei hinterlassen.
        let _ = std::fs::remove_file(self.path.with_extension("json.tmp"));
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(file_error(error)),
        }
    }
}

/// Die Ablage, die der Launcher auf dieser Plattform benutzt.
///
/// macOS kommt ohne Schlüsselbund aus (siehe [`FileStore`]); Windows und Linux
/// behalten den Anmeldedaten-Speicher des Systems.
#[cfg(target_os = "macos")]
pub type SystemStore = FileStore;
#[cfg(not(target_os = "macos"))]
pub type SystemStore = KeyringStore;

// ---------------------------------------------------------------------------
// Ausfallsichere Ablage
// ---------------------------------------------------------------------------

/// `true`, sobald der System-Speicher die Sitzung nicht halten konnte.
///
/// Dann liegt sie nur im Arbeitsspeicher: Die Anmeldung funktioniert, das
/// Konto überlebt aber keinen Neustart. Die Oberfläche liest dieses Flag und
/// warnt genau davor.
static STORAGE_DEGRADED: AtomicBool = AtomicBool::new(false);

/// Konnte die Sitzung nicht im System-Speicher abgelegt werden?
pub fn storage_degraded() -> bool {
    STORAGE_DEGRADED.load(Ordering::Relaxed)
}

fn set_storage_degraded(value: bool) {
    STORAGE_DEGRADED.store(value, Ordering::Relaxed);
}

fn is_store_unavailable(error: &SessionError) -> bool {
    matches!(
        error,
        SessionError::Unavailable(_) | SessionError::Backend(_)
    )
}

/// Sitzung für die Dauer des Prozesses, wenn der System-Speicher nicht
/// schreiben durfte. Prozessweit dieselbe: `session_manager()` wird bei jedem
/// Aufruf neu gebaut, und ein frischer Speicher wäre nach dem ersten Aufruf
/// wieder leer.
fn fallback_memory() -> &'static MemoryStore {
    static MEMORY: std::sync::OnceLock<MemoryStore> = std::sync::OnceLock::new();
    MEMORY.get_or_init(MemoryStore::new)
}

/// System-Speicher mit Rückfall auf den Arbeitsspeicher.
///
/// Der System-Speicher bleibt die erste Wahl. Verweigert er den Zugriff (oder
/// fehlt er ganz), landet die Sitzung im Arbeitsspeicher: die Anmeldung
/// funktioniert, das Konto überlebt aber keinen Neustart – und
/// [`storage_degraded`] sagt der Oberfläche, dass sie davor warnen muss.
///
/// Generisch über den inneren Speicher, damit Tests den verweigerten Fall
/// nachstellen können.
#[derive(Debug, Clone, Default)]
pub struct ResilientStore<S: SecretStore = SystemStore> {
    store: S,
}

impl ResilientStore<SystemStore> {
    pub fn new() -> Self {
        Self {
            store: SystemStore::default(),
        }
    }
}

impl<S: SecretStore> ResilientStore<S> {
    /// Rückfall-Speicher um eine beliebige Ablage (Tests).
    pub fn with_store(store: S) -> Self {
        Self { store }
    }
}

impl<S: SecretStore> SecretStore for ResilientStore<S> {
    fn write(&self, secret: &str) -> Result<()> {
        // Zuerst in den Speicher: selbst wenn der System-Speicher den
        // Schreibvorgang verweigert, bleibt die Anmeldung nutzbar.
        fallback_memory().write(secret)?;
        match self.store.write(secret) {
            Ok(()) => {
                set_storage_degraded(false);
                Ok(())
            }
            Err(error) if is_store_unavailable(&error) => {
                set_storage_degraded(true);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn read(&self) -> Result<Option<String>> {
        match self.store.read() {
            // Nur ein tatsächlich gelesener Datensatz belegt, dass der
            // Speicher wieder funktioniert. Ein leerer Eintrag sagt nichts
            // über den letzten Schreibversuch: sonst verschwände die Warnung,
            // obwohl die Sitzung weiter nur im Arbeitsspeicher liegt.
            Ok(Some(secret)) => {
                set_storage_degraded(false);
                Ok(Some(secret))
            }
            Ok(None) => fallback_memory().read(),
            Err(error) if is_store_unavailable(&error) => {
                set_storage_degraded(true);
                fallback_memory().read()
            }
            Err(error) => Err(error),
        }
    }

    /// Abmelden muss auch ohne System-Speicher gelingen – sonst bliebe der
    /// Nutzer in einer Sitzung gefangen, die er gerade beenden will. Der
    /// Arbeitsspeicher ist danach leer. Bleibt die Sitzung im System-Speicher
    /// trotzdem lesbar (etwa eine nur lesbare Sitzungsdatei), ist Erfolg eine
    /// Lüge: Der nächste Start würde den Nutzer wieder anmelden. Dann kommt
    /// der Fehler zurück.
    fn erase(&self) -> Result<()> {
        let _ = fallback_memory().erase();
        match self.store.erase() {
            Ok(()) => {
                set_storage_degraded(false);
                Ok(())
            }
            Err(error) if is_store_unavailable(&error) => {
                set_storage_degraded(true);
                if matches!(self.store.read(), Ok(Some(_))) {
                    Err(error)
                } else {
                    Ok(())
                }
            }
            Err(error) => Err(error),
        }
    }
}

// ---------------------------------------------------------------------------
// Sitzungsverwaltung
// ---------------------------------------------------------------------------

/// Kapselt Speichern, Laden und das lautlose Erneuern beim Start.
pub struct SessionManager<S: SecretStore> {
    store: S,
}

impl<S: SecretStore> SessionManager<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    /// Schreibt eine frisch angemeldete Sitzung in den Store. Ein bereits
    /// verbundenes Konto wird ersetzt, ein neues kommt dazu und wird aktiv.
    pub fn save(&self, outcome: &LoginOutcome) -> Result<StoredSession> {
        let session = StoredSession::from_outcome(outcome);
        let mut book = self.load_book()?;
        book.upsert(session.clone());
        self.save_book(&book)?;
        Ok(session)
    }

    /// Ersetzt das aktive Konto, ohne die Auswahl zu verändern.
    pub fn replace_account(&self, outcome: &LoginOutcome) -> Result<StoredSession> {
        let session = StoredSession::from_outcome(outcome);
        let mut book = self.load_book()?;
        book.replace(session.clone());
        if book.active.is_none() {
            book.active = Some(session.uuid.clone());
        }
        self.save_book(&book)?;
        Ok(session)
    }

    /// Liest alle Konten, ohne das Netz zu benutzen. Ein beschädigter Eintrag
    /// wird gemeldet; nur [`restore_account`](Self::restore_account) verwirft
    /// ihn, damit ein Lesefehler nicht unbemerkt eine Sitzung löscht.
    pub fn load_book(&self) -> Result<AccountBook> {
        let Some(raw) = self.store.read()? else {
            return Ok(AccountBook::default());
        };
        AccountBook::from_json(&raw)
    }

    pub fn save_book(&self, book: &AccountBook) -> Result<()> {
        if book.is_empty() {
            return self.store.erase();
        }
        self.store.write(&book.to_json()?)
    }

    /// Aktives Konto, ohne das Netz zu benutzen.
    pub fn load(&self) -> Result<Option<StoredSession>> {
        Ok(self.load_book()?.active_account().cloned())
    }

    pub fn set_active(&self, id: &str) -> Result<AccountBook> {
        let mut book = self.load_book()?;
        book.select(id);
        self.save_book(&book)?;
        Ok(book)
    }

    pub fn remove_account(&self, id: &str) -> Result<AccountBook> {
        let mut book = self.load_book()?;
        book.remove(id);
        self.save_book(&book)?;
        Ok(book)
    }

    pub fn clear(&self) -> Result<()> {
        self.store.erase()
    }

    /// Lädt die Sitzung beim Start und erneuert sie nur, wenn sie abgelaufen ist.
    ///
    /// - gültig → sofort zurück, kein Netzwerkzugriff
    /// - abgelaufen mit Refresh-Token → [`MicrosoftAuth::refresh`], Ergebnis wird gespeichert
    /// - abgelaufen ohne Refresh-Token oder `invalid_grant` → Sitzung wird gelöscht
    pub async fn restore(&self, auth: &MicrosoftAuth) -> Result<Option<StoredSession>> {
        self.restore_account(auth, None).await
    }

    /// Erneuert ein Konto (Standard: das aktive), wenn sein Token abgelaufen
    /// ist. Andere Konten bleiben unberührt.
    pub async fn restore_account(
        &self,
        auth: &MicrosoftAuth,
        account_id: Option<&str>,
    ) -> Result<Option<StoredSession>> {
        let mut book = match self.load_book() {
            Ok(book) => book,
            // Ein beschädigter Eintrag würde sonst bei jedem Start erneut
            // scheitern: einmal verwerfen und frisch anmelden lassen.
            Err(SessionError::Json(_)) | Err(SessionError::Corrupt(_)) => {
                self.clear()?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let session = match account_id {
            Some(id) => book
                .accounts
                .iter()
                .find(|account| account.uuid.eq_ignore_ascii_case(id))
                .cloned(),
            None => book.active_account().cloned(),
        };
        let Some(session) = session else {
            return Ok(None);
        };

        if session.tokens_valid(now_ms()) {
            return Ok(Some(session));
        }

        let Some(refresh_token) = session.refresh_token().map(str::to_string) else {
            // Abgelaufen und nicht erneuerbar: lieber sauber abmelden als
            // mit einem toten Token in den Startbefehl zu laufen.
            book.remove(&session.uuid);
            self.save_book(&book)?;
            return Ok(None);
        };

        match auth.refresh(&refresh_token).await {
            Ok(outcome) => {
                let refreshed = StoredSession::from_outcome(&outcome);
                book.replace(refreshed.clone());
                self.save_book(&book)?;
                Ok(Some(refreshed))
            }
            Err(AuthError::InvalidGrant) => {
                book.remove(&session.uuid);
                self.save_book(&book)?;
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{McProfile, MicrosoftTokens, MinecraftCredentials};

    fn outcome(mc_token: &str, refresh: Option<&str>) -> LoginOutcome {
        LoginOutcome {
            microsoft: MicrosoftTokens {
                access_token: "ms-token".to_string(),
                refresh_token: refresh.map(str::to_string),
                expires_at: now_ms() + 3_600_000,
            },
            minecraft: MinecraftCredentials {
                access_token: mc_token.to_string(),
                expires_at: now_ms() + 3_600_000,
                profile: McProfile {
                    id: "0123456789abcdef0123456789abcdef".to_string(),
                    name: "TestUser".to_string(),
                },
            },
        }
    }

    #[test]
    fn split_and_rejoin_preserve_every_character() {
        let secret = "x".repeat(CHUNK_CHARS * 3 + 17);
        let chunks = split_secret(&secret);
        assert_eq!(chunks.len(), 4);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.chars().count() <= CHUNK_CHARS));
        assert_eq!(chunks.concat(), secret);
    }

    #[test]
    fn split_handles_multibyte_characters() {
        // Umlaute und Emoji dürfen nicht an einer Byte-Grenze zerschnitten werden.
        let secret = "äöüß🎋".repeat(900);
        let chunks = split_secret(&secret);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.concat(), secret);
        for chunk in &chunks {
            let utf16_bytes: usize = chunk.encode_utf16().count() * 2;
            assert!(
                utf16_bytes <= 2560,
                "Teil ist {utf16_bytes} Byte UTF-16 und sprengt das Plattformlimit"
            );
        }
    }

    #[test]
    fn manifest_round_trips_and_rejects_nonsense() {
        assert_eq!(
            parse_manifest(&manifest_for(2, 7)),
            Some(Manifest {
                generation: 2,
                count: 7
            })
        );
        // Das alte Format ohne Generation bleibt lesbar.
        assert_eq!(
            parse_manifest("bamboo-session-v1:7"),
            Some(Manifest {
                generation: 0,
                count: 7
            })
        );
        assert_eq!(parse_manifest("bamboo-session-v1:1:0"), None);
        assert_eq!(parse_manifest(&manifest_for(1, MAX_CHUNKS + 1)), None);
        assert_eq!(parse_manifest("fremdes-format"), None);
        assert_eq!(parse_manifest("bamboo-session-v1:abc"), None);
    }

    /// Credential-Ablage im Speicher, die auf Wunsch mitten im Schreiben
    /// scheitert – so lässt sich ein Absturz nachstellen.
    #[derive(Default)]
    struct FakeEntries {
        entries: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
        writes: std::sync::Mutex<usize>,
        fail_at: std::sync::Mutex<Option<usize>>,
    }

    impl FakeEntries {
        /// Der angegebene Schreibvorgang (ab 0) scheitert.
        fn fail_on_write(&self, write: usize) {
            *self.writes.lock().unwrap() = 0;
            *self.fail_at.lock().unwrap() = Some(write);
        }

        fn allow_writes(&self) {
            *self.fail_at.lock().unwrap() = None;
            *self.writes.lock().unwrap() = 0;
        }

        fn keys(&self) -> Vec<String> {
            self.entries.lock().unwrap().keys().cloned().collect()
        }
    }

    impl CredentialEntries for FakeEntries {
        fn get(&self, name: &str) -> Result<Option<String>> {
            Ok(self.entries.lock().unwrap().get(name).cloned())
        }

        fn set(&self, name: &str, value: &str) -> Result<()> {
            let mut writes = self.writes.lock().unwrap();
            if *self.fail_at.lock().unwrap() == Some(*writes) {
                return Err(SessionError::Backend("Testfehler".to_string()));
            }
            *writes += 1;
            self.entries
                .lock()
                .unwrap()
                .insert(name.to_string(), value.to_string());
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<bool> {
            Ok(self.entries.lock().unwrap().remove(name).is_some())
        }
    }

    #[test]
    fn a_failed_write_leaves_the_previous_session_intact() {
        let entries = FakeEntries::default();
        let old = "a".repeat(CHUNK_CHARS * 3 + 7);
        write_secret(&entries, KEYRING_ENTRY, &old).unwrap();

        // Ein Teil des neuen Standes scheitert: Das Manifest bleibt das alte.
        let next = "b".repeat(CHUNK_CHARS * 2 + 1);
        entries.fail_on_write(1);
        assert!(write_secret(&entries, KEYRING_ENTRY, &next).is_err());
        assert_eq!(
            read_secret(&entries, KEYRING_ENTRY).unwrap().as_deref(),
            Some(old.as_str())
        );

        // Auch ein Fehler beim Manifest-Schreiben darf die Konten nicht kosten.
        entries.fail_on_write(3);
        assert!(write_secret(&entries, KEYRING_ENTRY, &next).is_err());
        assert_eq!(
            read_secret(&entries, KEYRING_ENTRY).unwrap().as_deref(),
            Some(old.as_str())
        );

        // Danach bleibt nur der neue Stand übrig – auch die Teile des
        // gescheiterten Versuchs in derselben Generation sind weg.
        entries.allow_writes();
        write_secret(&entries, KEYRING_ENTRY, "neu").unwrap();
        assert_eq!(
            read_secret(&entries, KEYRING_ENTRY).unwrap().as_deref(),
            Some("neu")
        );
        assert_eq!(
            entries.keys(),
            vec![
                "microsoft-session".to_string(),
                "microsoft-session.2.0".to_string()
            ]
        );
    }

    #[test]
    fn a_manifest_without_generation_still_reads() {
        let entries = FakeEntries::default();
        entries.set(KEYRING_ENTRY, "bamboo-session-v1:2").unwrap();
        entries
            .set("microsoft-session.0", &"x".repeat(CHUNK_CHARS))
            .unwrap();
        entries.set("microsoft-session.1", "rest").unwrap();

        let legacy = format!("{}rest", "x".repeat(CHUNK_CHARS));
        assert_eq!(
            read_secret(&entries, KEYRING_ENTRY).unwrap().as_deref(),
            Some(legacy.as_str())
        );

        // Der nächste Schreibvorgang räumt die alten Teile weg.
        write_secret(&entries, KEYRING_ENTRY, "kurz").unwrap();
        assert_eq!(
            entries.keys(),
            vec![
                "microsoft-session".to_string(),
                "microsoft-session.1.0".to_string()
            ]
        );
    }

    #[test]
    fn leftovers_of_a_crashed_write_are_cleaned_up() {
        let entries = FakeEntries::default();
        write_secret(&entries, KEYRING_ENTRY, "alt").unwrap();
        // Ein harter Absturz hinterlässt Teile, die das Manifest nicht kennt.
        entries.set("microsoft-session.1.4", "Rest").unwrap();

        write_secret(&entries, KEYRING_ENTRY, "neu").unwrap();
        assert_eq!(
            entries.keys(),
            vec![
                "microsoft-session".to_string(),
                "microsoft-session.2.0".to_string()
            ]
        );
    }

    #[test]
    fn erase_removes_manifest_and_every_part() {
        let entries = FakeEntries::default();
        write_secret(&entries, KEYRING_ENTRY, &"q".repeat(CHUNK_CHARS * 2 + 1)).unwrap();
        // Lücken und Altbestand aus der Zeit vor den Generationen.
        entries.set("microsoft-session.1.5", "Rest").unwrap();
        entries.set("microsoft-session.2", "alte Sitzung").unwrap();

        erase_secret(&entries, KEYRING_ENTRY).unwrap();
        assert!(entries.keys().is_empty(), "Reste: {:?}", entries.keys());
        assert!(read_secret(&entries, KEYRING_ENTRY).unwrap().is_none());
    }

    #[test]
    fn memory_store_round_trips_a_session() {
        let manager = SessionManager::new(MemoryStore::new());
        assert!(manager.load().unwrap().is_none());

        let saved = manager.save(&outcome("mc-token", Some("refresh"))).unwrap();
        assert_eq!(saved.username, "TestUser");

        let loaded = manager.load().unwrap().unwrap();
        assert_eq!(loaded.minecraft_access_token, "mc-token");
        assert_eq!(loaded.refresh_token(), Some("refresh"));
        assert_eq!(loaded.account().username, "TestUser");

        manager.clear().unwrap();
        assert!(manager.load().unwrap().is_none());
    }

    #[test]
    fn account_from_session_uses_microsoft_login() {
        let session = StoredSession::from_outcome(&outcome("mc-token", None));
        let account = session.account();
        assert_eq!(account.user_type, UserType::Msa);
        assert_eq!(account.access_token, "mc-token");
        assert_eq!(account.uuid, "0123456789abcdef0123456789abcdef");
    }

    #[test]
    fn tokens_are_refreshed_before_they_expire() {
        let now = 1_000_000;
        let mut session = StoredSession::from_outcome(&outcome("mc-token", None));
        session.minecraft_expires_at = now + EXPIRY_MARGIN_MS + 1;
        assert!(session.tokens_valid(now));

        session.minecraft_expires_at = now + EXPIRY_MARGIN_MS;
        assert!(!session.tokens_valid(now));

        session.minecraft_expires_at = now - 1;
        assert!(!session.tokens_valid(now));
    }

    #[test]
    fn blank_refresh_token_counts_as_absent() {
        let mut session = StoredSession::from_outcome(&outcome("mc-token", Some("")));
        assert_eq!(session.refresh_token(), None);
        session.microsoft_refresh_token = Some("echt".to_string());
        assert_eq!(session.refresh_token(), Some("echt"));
    }

    #[test]
    fn expiry_is_described_in_human_units() {
        let now = 1_000_000_000;
        assert_eq!(describe_expiry(now, now), "abgelaufen");
        assert_eq!(
            describe_expiry(now + 30_000, now),
            "noch 30 Sekunden gültig"
        );
        assert_eq!(
            describe_expiry(now + 600_000, now),
            "noch 10 Minuten gültig"
        );
        assert_eq!(
            describe_expiry(now + 7_200_000, now),
            "noch 2 Stunden gültig"
        );
        assert_eq!(
            describe_expiry(now + 172_800_000, now),
            "noch 2 Tagen gültig"
        );
    }

    fn session(uuid: &str, name: &str) -> StoredSession {
        StoredSession {
            username: name.to_string(),
            uuid: uuid.to_string(),
            minecraft_access_token: format!("token-{uuid}"),
            minecraft_expires_at: 9_999_999_999_999,
            microsoft_access_token: String::new(),
            microsoft_refresh_token: None,
            microsoft_expires_at: 0,
        }
    }

    #[test]
    fn several_accounts_survive_a_round_trip() {
        let manager = SessionManager::new(MemoryStore::new());
        let mut book = AccountBook::default();
        book.upsert(session("aaa", "Alpha"));
        book.upsert(session("bbb", "Beta"));
        manager.save_book(&book).unwrap();

        let loaded = manager.load_book().unwrap();
        assert_eq!(loaded.accounts.len(), 2);
        assert_eq!(loaded.active_account().unwrap().username, "Beta");

        // Switching keeps both accounts and only changes the selection.
        assert!(manager.set_active("aaa").unwrap().active.as_deref() == Some("aaa"));
        assert_eq!(manager.load_book().unwrap().accounts.len(), 2);

        // Removing the active account falls back to the remaining one.
        let remaining = manager.remove_account("aaa").unwrap();
        assert_eq!(remaining.accounts.len(), 1);
        assert_eq!(remaining.active.as_deref(), Some("bbb"));
    }

    #[test]
    fn a_legacy_single_session_becomes_the_first_account() {
        let store = MemoryStore::new();
        store
            .write(&serde_json::to_string(&session("ccc", "Legacy")).unwrap())
            .unwrap();
        let manager = SessionManager::new(store);
        let book = manager.load_book().unwrap();
        assert_eq!(book.accounts.len(), 1);
        assert_eq!(book.active.as_deref(), Some("ccc"));
        assert_eq!(manager.load().unwrap().unwrap().username, "Legacy");
    }

    #[test]
    fn corrupt_payload_is_reported_not_swallowed() {
        let store = MemoryStore::new();
        store.write("{ kein json").unwrap();
        let manager = SessionManager::new(store);
        assert!(matches!(manager.load(), Err(SessionError::Json(_))));
    }

    #[tokio::test]
    async fn corrupt_session_is_discarded_on_restore() {
        use crate::auth::{AuthConfig, AuthEndpoints};

        // Alle Endpunkte sind tot: Ein Aufruf hier wäre ein Fehler.
        let auth = MicrosoftAuth::with_config(AuthConfig {
            endpoints: AuthEndpoints {
                authority: "http://127.0.0.1:1".to_string(),
                xbox_user: "http://127.0.0.1:1/xbl".to_string(),
                xsts: "http://127.0.0.1:1/xsts".to_string(),
                minecraft_login: "http://127.0.0.1:1/login".to_string(),
                minecraft_profile: "http://127.0.0.1:1/profile".to_string(),
            },
            ..AuthConfig::default()
        });

        let store = MemoryStore::new();
        store.write("{ kein json").unwrap();
        let manager = SessionManager::new(store);

        assert!(manager.restore(&auth).await.unwrap().is_none());
        assert!(
            manager.store().read().unwrap().is_none(),
            "beschädigte Sitzung muss verworfen werden"
        );
    }

    /// Der Fall, für den `ResilientStore` existiert: der System-Speicher
    /// verweigert den Zugriff. Die Anmeldung muss trotzdem klappen und die
    /// Warnung gesetzt bleiben, bis wirklich wieder gespeichert wird.
    #[test]
    fn a_denied_store_keeps_the_session_in_memory() {
        struct Denied;
        impl SecretStore for Denied {
            fn write(&self, _: &str) -> Result<()> {
                Err(SessionError::Unavailable("verweigert".to_string()))
            }
            fn read(&self) -> Result<Option<String>> {
                Err(SessionError::Unavailable("verweigert".to_string()))
            }
            fn erase(&self) -> Result<()> {
                Err(SessionError::Unavailable("verweigert".to_string()))
            }
        }

        struct Empty;
        impl SecretStore for Empty {
            fn write(&self, _: &str) -> Result<()> {
                Err(SessionError::Backend("kein Zugriff".to_string()))
            }
            fn read(&self) -> Result<Option<String>> {
                Ok(None)
            }
            fn erase(&self) -> Result<()> {
                Ok(())
            }
        }

        let _ = fallback_memory().erase();
        let store = ResilientStore::with_store(Denied);
        assert!(
            store.write("geheim").is_ok(),
            "Anmeldung darf nicht scheitern"
        );
        assert!(storage_degraded(), "die Oberfläche muss warnen können");
        assert_eq!(store.read().unwrap().as_deref(), Some("geheim"));
        assert!(
            storage_degraded(),
            "der Rückfall darf die Warnung nicht löschen"
        );

        // Ein leerer Schlüsselbund belegt nicht, dass gespeichert wurde.
        let _ = fallback_memory().erase();
        let empty = ResilientStore::with_store(Empty);
        assert_eq!(empty.read().unwrap(), None);
        assert!(
            storage_degraded(),
            "Ok(None) darf die Warnung nicht aufheben"
        );
        assert!(empty.erase().is_ok());
    }

    /// Ein Abmelden, das die Sitzung nicht wirklich entfernt, darf nicht als
    /// Erfolg gelten – sonst wäre der Nutzer beim nächsten Start wieder drin.
    #[test]
    fn a_session_that_survives_erasing_is_reported() {
        struct Stubborn;

        impl SecretStore for Stubborn {
            fn write(&self, _: &str) -> Result<()> {
                Ok(())
            }
            fn read(&self) -> Result<Option<String>> {
                Ok(Some("noch da".to_string()))
            }
            fn erase(&self) -> Result<()> {
                Err(SessionError::Backend("nur lesbar".to_string()))
            }
        }

        let store = ResilientStore::with_store(Stubborn);
        assert!(
            store.erase().is_err(),
            "eine weiter lesbare Sitzung ist nicht abgemeldet"
        );
    }

    #[test]
    fn file_store_round_trips_a_session_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("neu").join("session.json");
        let store = FileStore::with_path(&path);

        assert_eq!(store.read().unwrap(), None, "noch keine Sitzung");
        assert!(store.erase().is_ok(), "Löschen ohne Datei ist kein Fehler");

        store.write("geheim").unwrap();
        assert_eq!(store.read().unwrap().as_deref(), Some("geheim"));
        store.write("neu").unwrap();
        assert_eq!(store.read().unwrap().as_deref(), Some("neu"));
        assert!(
            !path.with_extension("json.tmp").exists(),
            "die Nachbardatei darf nach dem Umbenennen nicht liegen bleiben"
        );

        store.erase().unwrap();
        assert_eq!(store.read().unwrap(), None);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_session_file_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        FileStore::with_path(&path).write("geheim").unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "andere Benutzer dürfen nicht lesen");
    }

    /// Der macOS-Weg über einen Neustart: derselbe Pfad, neue Instanz.
    #[test]
    fn a_file_backed_session_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");

        let manager = SessionManager::new(FileStore::with_path(&path));
        manager.save(&outcome("mc-token", Some("refresh"))).unwrap();

        let restarted = SessionManager::new(FileStore::with_path(&path));
        let loaded = restarted.load().unwrap().expect("Sitzung nach Neustart");
        assert_eq!(loaded.username, "TestUser");
        assert_eq!(loaded.minecraft_access_token, "mc-token");
        assert_eq!(loaded.refresh_token(), Some("refresh"));
    }
}
