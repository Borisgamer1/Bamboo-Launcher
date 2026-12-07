//! Zwischenspeicher für erkannte Inhalte.
//!
//! Jede Mod wird über ihren Hash bei Modrinth und CurseForge gesucht. Das
//! Ergebnis ändert sich nur, wenn die Datei sich ändert, deshalb wird es pro
//! Instanz in `bamboo/identified.json` abgelegt. Schlüssel ist Ordnertyp und
//! Dateiname; Größe und Änderungszeit entscheiden, ob der Eintrag noch gilt.
//! So zeigt der Inhalt-Tab bekannte Namen auch dann, wenn gerade keine Quelle
//! erreichbar ist.

use super::identify::Identified;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "identified.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    size: u64,
    modified: u64,
    identified: Identified,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct IdentityCache {
    #[serde(default)]
    entries: HashMap<String, Entry>,
    #[serde(skip)]
    dirty: bool,
}

impl IdentityCache {
    pub fn path(instance_dir: &Path) -> PathBuf {
        instance_dir.join("bamboo").join(FILE_NAME)
    }

    pub fn load(instance_dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(instance_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Liefert nur, wenn Größe und Änderungszeit exakt zur Datei passen.
    pub fn get(&self, key: &str, size: u64, modified: u64) -> Option<&Identified> {
        let entry = self.entries.get(key)?;
        if entry.size != size || entry.modified != modified {
            return None;
        }
        Some(&entry.identified)
    }

    pub fn insert(&mut self, key: String, size: u64, modified: u64, identified: Identified) {
        self.entries.insert(
            key,
            Entry {
                size,
                modified,
                identified,
            },
        );
        self.dirty = true;
    }

    /// Wie `get`, akzeptiert aber bei gleicher Dateigröße eine geänderte
    /// Änderungszeit. Repacker und Kopierer schreiben JARs neu, ohne ihren
    /// Inhalt zu ändern; ohne diese Toleranz fielen Name und Icon weg und
    /// müssten erneut gesucht werden. Der zweite Wert sagt, ob der Treffer
    /// exakt ist: ein nur gleich großer Treffer kann zu ersetztem Inhalt
    /// gehören und darf die Erkennung nicht als erledigt gelten lassen.
    pub fn get_fuzzy(&self, key: &str, size: u64, modified: u64) -> Option<(&Identified, bool)> {
        let entry = self.entries.get(key)?;
        if entry.size != size {
            return None;
        }
        Some((&entry.identified, entry.modified == modified))
    }

    /// Eintrag unabhängig von Größe und Änderungszeit. Beim Ersetzen einer
    /// Datei stehen die neuen Werte noch nicht fest, der alte Eintrag aber
    /// liefert den Projektnamen, den ein Update nicht überschreiben darf.
    pub fn peek(&self, key: &str) -> Option<&Identified> {
        self.entries.get(key).map(|entry| &entry.identified)
    }

    /// Entfernt den Eintrag einer gelöschten oder ersetzten Datei.
    pub fn remove(&mut self, key: &str) -> bool {
        if self.entries.remove(key).is_some() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Benennt den Eintrag einer Datei um. Deaktivieren ändert nur den
    /// Dateinamen (`x.jar` → `x.jar.disabled`), nicht den Inhalt; ohne das
    /// Umbenennen fehlten Name und Icon bis zur nächsten Suche.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        if from == to || self.entries.contains_key(to) {
            return false;
        }
        let Some(entry) = self.entries.remove(from) else {
            return false;
        };
        self.entries.insert(to.to_string(), entry);
        self.dirty = true;
        true
    }

    /// Schreibfehler dürfen den Inhalt-Tab nicht stören; dann bleibt der
    /// Speicher eben ungenutzt.
    pub fn save(&mut self, instance_dir: &Path) {
        if !self.dirty {
            return;
        }
        let path = Self::path(instance_dir);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(self) {
            if std::fs::write(&path, bytes).is_ok() {
                self.dirty = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identified(name: &str) -> Identified {
        Identified {
            source: "modrinth".to_string(),
            project_id: "abc".to_string(),
            slug: "abc".to_string(),
            name: name.to_string(),
            icon_url: String::new(),
            version_number: "1.0".to_string(),
        }
    }

    #[test]
    fn round_trips_through_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut cache = IdentityCache::load(dir.path());
        cache.insert("mods/a.jar".to_string(), 10, 20, identified("A"));

        let loaded = IdentityCache::load(dir.path());
        assert!(loaded.get("mods/a.jar", 10, 20).is_none(), "not saved yet");

        cache.save(dir.path());
        let loaded = IdentityCache::load(dir.path());
        assert_eq!(
            loaded
                .get("mods/a.jar", 10, 20)
                .map(|entry| entry.name.as_str()),
            Some("A")
        );
    }

    #[test]
    fn a_changed_file_invalidates_its_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut cache = IdentityCache::load(dir.path());
        cache.insert("mods/a.jar".to_string(), 10, 20, identified("A"));

        assert!(cache.get("mods/a.jar", 11, 20).is_none());
        assert!(cache.get("mods/a.jar", 10, 21).is_none());
        assert!(cache.get("mods/a.jar", 10, 20).is_some());
    }

    #[test]
    fn a_touched_file_keeps_its_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut cache = IdentityCache::load(dir.path());
        cache.insert("mods/a.jar".to_string(), 10, 20, identified("A"));

        // Gleiche Größe, neue Änderungszeit: Repacker und Kopierer schreiben
        // die Datei neu, ohne ihren Inhalt zu ändern.
        assert_eq!(
            cache.get_fuzzy("mods/a.jar", 10, 21).map(|(_, exact)| exact),
            Some(false)
        );
        assert_eq!(
            cache.get_fuzzy("mods/a.jar", 10, 20).map(|(_, exact)| exact),
            Some(true)
        );
        assert!(cache.get_fuzzy("mods/a.jar", 11, 20).is_none());
        assert!(cache.get_fuzzy("mods/b.jar", 10, 20).is_none());
    }

    #[test]
    fn renaming_and_removing_only_touch_their_own_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut cache = IdentityCache::load(dir.path());
        cache.insert("mods/a.jar".to_string(), 10, 20, identified("A"));

        assert!(cache.rename("mods/a.jar", "mods/a.jar.disabled"));
        assert!(cache.get("mods/a.jar", 10, 20).is_none());
        assert!(cache.get("mods/a.jar.disabled", 10, 20).is_some());
        assert!(!cache.rename("mods/a.jar", "mods/b.jar"));
        assert!(cache.remove("mods/a.jar.disabled"));
        assert!(!cache.remove("mods/a.jar.disabled"));
    }

    #[test]
    fn corrupt_cache_starts_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("bamboo")).expect("bamboo");
        std::fs::write(IdentityCache::path(dir.path()), "{ kaputt").expect("write");

        let cache = IdentityCache::load(dir.path());
        assert!(cache.get("mods/a.jar", 10, 20).is_none());
    }

    #[test]
    fn save_without_changes_writes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut cache = IdentityCache::load(dir.path());
        cache.save(dir.path());
        assert!(!IdentityCache::path(dir.path()).exists());
    }
}
