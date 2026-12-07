//! Kleiner HTTP-Layer für die Mod-APIs.
//!
//! Beide Quellen brauchen dasselbe: JSON, Retry bei 429/5xx und klare Fehler
//! mit Provider-Namen. CurseForge bekommt zusätzlich einen API-Key, bei
//! mehreren Keys mit automatischem Wechsel.

use super::{ModError, ModSource, Result};
use reqwest::header::{ACCEPT, RETRY_AFTER};
use serde::de::DeserializeOwned;
use std::time::Duration;

const ATTEMPTS: u32 = 3;
const BASE_DELAY: Duration = Duration::from_millis(500);
const MAX_DELAY: Duration = Duration::from_secs(10);
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const SNIPPET_CHARS: usize = 200;

pub(crate) struct ApiClient {
    client: reqwest::Client,
    base: String,
    provider: ModSource,
    /// Wechselnde API-Keys (CurseForge). Ein abgelehnter Key darf die Anfrage
    /// nicht scheitern lassen, solange ein weiterer hinterlegt ist: CurseForge
    /// sperrt einzelne Keys durchaus nur für bestimmte Endpunkte.
    api_keys: Vec<String>,
    /// Zuletzt akzeptierter Key. CurseForge lehnt den gebündelten Primär-Key
    /// bei der Suche ab; ohne dieses Gedächtnis würde jede Anfrage erneut mit
    /// einem 403 beginnen.
    preferred_key: std::sync::Mutex<Option<String>>,
}

impl ApiClient {
    pub fn new(base: impl Into<String>, provider: ModSource) -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!(
                "BambooLauncher/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/bamboo-launcher)"
            ))
            .build()
            .map_err(|error| ModError::Network {
                provider: provider.label(),
                message: error.to_string(),
            })?;
        Ok(Self {
            client,
            base: base.into().trim_end_matches('/').to_string(),
            provider,
            api_keys: Vec::new(),
            preferred_key: std::sync::Mutex::new(None),
        })
    }

    /// Keys, die der Reihe nach versucht werden, wenn die API einen ablehnt.
    /// Leere Einträge fallen weg; ohne Keys wird kein `x-api-key` gesendet.
    pub fn with_api_keys(mut self, keys: Vec<String>) -> Self {
        self.api_keys = keys
            .into_iter()
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
            .collect();
        self
    }

    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let (status, body) = self.send(reqwest::Method::GET, path, query, None).await?;
        self.decode(path, status, body)
    }

    /// POST mit JSON-Body. Modrinth beantwortet Hashes und CurseForge
    /// Fingerprints nur so; beides sind Massenabfragen, die nicht in die URL
    /// passen.
    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T> {
        let (status, bytes) = self
            .send(reqwest::Method::POST, path, &[], Some(body))
            .await?;
        self.decode(path, status, bytes)
    }

    /// Wie [`get`](Self::get), aber 403/404 sind ein erwartetes "gibt es nicht".
    pub async fn get_optional<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Option<T>> {
        let (status, body) = self.send(reqwest::Method::GET, path, query, None).await?;
        if status == 403 || status == 404 {
            return Ok(None);
        }
        self.decode(path, status, body).map(Some)
    }

    fn decode<T: DeserializeOwned>(&self, path: &str, status: u16, body: Vec<u8>) -> Result<T> {
        if status == 401 || status == 403 {
            return Err(ModError::Unauthorized {
                provider: self.provider.label(),
                status,
            });
        }
        if status == 404 {
            return Err(ModError::NotFound {
                provider: self.provider.label(),
                what: path.to_string(),
            });
        }
        if !(200..300).contains(&status) {
            return Err(ModError::Http {
                provider: self.provider.label(),
                status,
                message: snippet(&String::from_utf8_lossy(&body)),
            });
        }
        serde_json::from_slice(&body).map_err(|error| ModError::Provider {
            provider: self.provider.label(),
            message: format!("Ungültige JSON-Antwort von {path}: {error}"),
        })
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&serde_json::Value>,
    ) -> Result<(u16, Vec<u8>)> {
        if !path.starts_with('/') {
            return Err(ModError::Provider {
                provider: self.provider.label(),
                message: format!("Interner Pfad ohne führenden Slash: {path}"),
            });
        }
        let url = format!("{}{}", self.base, path);
        let mut ordered: Vec<&str> = self.api_keys.iter().map(String::as_str).collect();
        let preferred = self
            .preferred_key
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        if let Some(preferred) = preferred {
            if let Some(position) = ordered.iter().position(|key| *key == preferred) {
                let key = ordered.remove(position);
                ordered.insert(0, key);
            }
        }
        let keys: Vec<Option<&str>> = if ordered.is_empty() {
            vec![None]
        } else {
            ordered.into_iter().map(Some).collect()
        };
        'keys: for (key_index, key) in keys.iter().enumerate() {
            let mut last_error: Option<ModError> = None;

            for attempt in 1..=ATTEMPTS {
                let mut request = self
                    .client
                    .request(method.clone(), &url)
                    .query(query)
                    .header(ACCEPT, "application/json");
                if let Some(key) = key {
                    request = request.header("x-api-key", *key);
                }
                if let Some(body) = body {
                    request = request.json(body);
                }

                let response = match request.send().await {
                    Ok(response) => response,
                    Err(error) => {
                        let retryable =
                            error.is_timeout() || error.is_connect() || error.is_request();
                        last_error = Some(ModError::Network {
                            provider: self.provider.label(),
                            message: error.to_string(),
                        });
                        if retryable && attempt < ATTEMPTS {
                            tokio::time::sleep(backoff(attempt)).await;
                            continue;
                        }
                        break;
                    }
                };

                let status = response.status().as_u16();
                let retry_after = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .map(|delay| delay.min(MAX_DELAY));

                if let Some(length) = response.content_length() {
                    if length > MAX_BODY_BYTES as u64 {
                        return Err(ModError::Provider {
                            provider: self.provider.label(),
                            message: format!("Antwort von {path} ist zu groß ({length} Byte)."),
                        });
                    }
                }

                let bytes = match response.bytes().await {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        last_error = Some(ModError::Network {
                            provider: self.provider.label(),
                            message: error.to_string(),
                        });
                        if attempt < ATTEMPTS {
                            tokio::time::sleep(backoff(attempt)).await;
                            continue;
                        }
                        break;
                    }
                };

                // Nur ein Key-Fehler rechtfertigt den nächsten Key; ein 403 aus
                // einem anderen Grund (etwa ein gesperrter Download) behält seine
                // Bedeutung. Der letzte Key wird nicht weitergereicht, seine
                // Antwort geht als klarer Key-Fehler an den Aufrufer.
                let rejected = is_rejected_key(status, &bytes);
                if rejected && key_index + 1 < keys.len() {
                    continue 'keys;
                }

                if status == 429 || (500..600).contains(&status) {
                    if attempt < ATTEMPTS {
                        let delay = retry_after.unwrap_or_else(|| backoff(attempt));
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    if status == 429 {
                        return Err(ModError::RateLimited {
                            provider: self.provider.label(),
                        });
                    }
                }

                // Nur einen akzeptierten Key merken: sonst startete die
                // nächste Anfrage wieder mit dem abgelehnten.
                if let (false, Some(key)) = (rejected, key) {
                    if let Ok(mut slot) = self.preferred_key.lock() {
                        *slot = Some((*key).to_string());
                    }
                }
                return Ok((status, bytes.to_vec()));
            }

            if let Some(error) = last_error {
                return Err(error);
            }
        }

        Err(ModError::Network {
            provider: self.provider.label(),
            message: "Anfrage ohne Antwort abgebrochen".to_string(),
        })
    }
}

/// CurseForge nennt einen abgelehnten Key im Text ("API Key missing or
/// invalid"). Nur dann lohnt der nächste Key; ein 403 wegen einer gesperrten
/// Datei hat einen anderen Text und darf keinen Key-Wechsel auslösen.
fn is_rejected_key(status: u16, body: &[u8]) -> bool {
    if status != 401 && status != 403 {
        return false;
    }
    if status == 401 {
        return true;
    }
    let text = String::from_utf8_lossy(body).to_ascii_lowercase();
    text.contains("api key") || text.contains("api-key") || text.contains("api_key")
}

fn backoff(attempt: u32) -> Duration {
    let factor = 1u32 << (attempt.saturating_sub(1).min(4));
    (BASE_DELAY * factor).min(MAX_DELAY)
}

fn snippet(body: &str) -> String {
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return "leere Antwort".to_string();
    }
    let mut text: String = compact.chars().take(SNIPPET_CHARS).collect();
    if compact.chars().count() > SNIPPET_CHARS {
        text.push('…');
    }
    text
}
