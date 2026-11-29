//! Minecraft-Serverliste-Ping: Handshake, Status-Anfrage, Status-Antwort.
//!
//! Jeder Ping hat ein festes Zeitbudget. Die Adresse wird selbst aufgelöst und
//! IPv4 zuerst verbunden: ein IPv6-Ziel ohne Route darf den Ping nicht
//! auffressen. Auch die Antwort hat ein eigenes Limit – ein Port, der die
//! Verbindung annimmt und dann schweigt, blockiert die Oberfläche nicht mehr.
//!
//! Ohne ausdrücklichen Port fragt der Ping zuerst den SRV-Record
//! `_minecraft._tcp.<host>` ab. Große Netzwerke wie `hypixel.net` oder
//! `2b2t.org` haben keinen A-Record auf Port 25565; ohne SRV sähen sie offline
//! aus. Die Abfrage läuft über DNS-over-HTTPS, weil der Systemauflöser von
//! Rust keine SRV-Records liefert. Schlägt sie fehl, wird direkt verbunden.

use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const DNS_BUDGET: Duration = Duration::from_secs(2);
const CONNECT_BUDGET: Duration = Duration::from_secs(2);
const RESPONSE_BUDGET: Duration = Duration::from_secs(3);
const TOTAL_BUDGET: Duration = Duration::from_secs(6);
const SRV_BUDGET: Duration = Duration::from_secs(2);
const DNS_OVER_HTTPS: &str = "https://cloudflare-dns.com/dns-query";

/// Pingt eine Adresse (`host`, `host:port` oder `[::1]:port`).
pub async fn ping(address: &str) -> Result<Value, String> {
    tokio::time::timeout(TOTAL_BUDGET, ping_within(address))
        .await
        .map_err(|_| "Zeitüberschreitung".to_string())?
}

async fn ping_within(address: &str) -> Result<Value, String> {
    let target = split_address(address);
    if target.host.trim().is_empty() {
        return Err("Keine Adresse".to_string());
    }

    let mut stream = connect(&target).await?;

    let mut handshake = Vec::new();
    write_varint(&mut handshake, 0x00);
    write_varint(&mut handshake, 767);
    write_varint(&mut handshake, target.host.len() as i32);
    handshake.extend_from_slice(target.host.as_bytes());
    handshake.extend_from_slice(&target.port.to_be_bytes());
    write_varint(&mut handshake, 1);
    let mut packet = Vec::new();
    write_varint(&mut packet, handshake.len() as i32);
    packet.extend_from_slice(&handshake);
    // Status-Anfrage: Länge 1, Paket-ID 0.
    packet.extend_from_slice(&[0x01, 0x00]);

    let started = Instant::now();
    stream
        .write_all(&packet)
        .await
        .map_err(|error| error.to_string())?;
    let text = tokio::time::timeout(RESPONSE_BUDGET, read_status(&mut stream))
        .await
        .map_err(|_| "Zeitüberschreitung".to_string())??;
    let latency = started.elapsed().as_millis() as u64;

    let status: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    Ok(json!({
        "online": true,
        "playersOnline": status.pointer("/players/online").and_then(Value::as_u64).unwrap_or(0),
        "playersMax": status.pointer("/players/max").and_then(Value::as_u64).unwrap_or(0),
        "motd": motd(&status),
        "ping": latency,
        "version": status.pointer("/version/name").and_then(Value::as_str).unwrap_or(""),
        "icon": status.get("favicon").and_then(Value::as_str),
    }))
}

/// Ziel eines Pings: der Name aus dem Handshake, der Port und ob der Nutzer
/// diesen Port selbst geschrieben hat. Nur ohne ausdrücklichen Port gilt der
/// SRV-Record, so schreibt es auch Minecraft.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
    explicit_port: bool,
}

fn split_address(address: &str) -> Target {
    let address = address.trim();
    if let Some(rest) = address.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|port| port.parse().ok())
                .unwrap_or(25565);
            return Target {
                host: host.to_string(),
                port,
                explicit_port: tail.starts_with(':'),
            };
        }
    }
    match address.rsplit_once(':') {
        Some((host, port))
            if !host.contains(':')
                && !port.is_empty()
                && port.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            Target {
                host: host.to_string(),
                port: port.parse().unwrap_or(25565),
                explicit_port: true,
            }
        }
        _ => Target {
            host: address.to_string(),
            port: 25565,
            explicit_port: false,
        },
    }
}

async fn connect(target: &Target) -> Result<TcpStream, String> {
    let mut candidates: Vec<(String, u16)> = Vec::new();
    if !target.explicit_port {
        if let Some(record) = resolve_srv(&target.host).await {
            candidates.push(record);
        }
    }
    candidates.push((target.host.clone(), target.port));

    let mut last_error = "Verbindung fehlgeschlagen".to_string();
    for (host, port) in candidates {
        match connect_host(&host, port).await {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// SRV-Record über DNS-over-HTTPS. Best effort: jeder Fehler bedeutet nur,
/// dass der Ping ohne Weiterleitung versucht wird.
async fn resolve_srv(host: &str) -> Option<(String, u16)> {
    if host.parse::<std::net::IpAddr>().is_ok() || host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(SRV_BUDGET)
        .user_agent(concat!("BambooLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;
    let answer: Value = client
        .get(DNS_OVER_HTTPS)
        .query(&[("name", format!("_minecraft._tcp.{host}")), ("type", "SRV".to_string())])
        .header(reqwest::header::ACCEPT, "application/dns-json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    parse_srv_answer(&answer)
}

/// Wählt aus einer DoH-Antwort den SRV-Record mit der kleinsten Priorität
/// (bei Gleichstand das größere Gewicht). Ein Ziel `.` heißt „kein Dienst“.
fn parse_srv_answer(answer: &Value) -> Option<(String, u16)> {
    let records = answer.get("Answer")?.as_array()?;
    let mut best: Option<(u16, u16, String, u16)> = None;
    for record in records {
        if record.get("type").and_then(Value::as_u64) != Some(33) {
            continue;
        }
        let Some(data) = record.get("data").and_then(Value::as_str) else {
            continue;
        };
        let mut parts = data.split_whitespace();
        let (Some(priority), Some(weight), Some(port), Some(target)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(priority), Ok(weight), Ok(port)) =
            (priority.parse::<u16>(), weight.parse::<u16>(), port.parse::<u16>())
        else {
            continue;
        };
        let target = target.trim_end_matches('.').to_string();
        if target.is_empty() || target == "." {
            continue;
        }
        let better = match &best {
            None => true,
            Some((best_priority, best_weight, _, _)) => {
                priority < *best_priority || (priority == *best_priority && weight > *best_weight)
            }
        };
        if better {
            best = Some((priority, weight, target, port));
        }
    }
    best.map(|(_, _, target, port)| (target, port))
}

async fn connect_host(host: &str, port: u16) -> Result<TcpStream, String> {
    let resolved = tokio::time::timeout(DNS_BUDGET, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| "Namensauflösung zu langsam".to_string())?
        .map_err(|error| format!("Adresse nicht gefunden: {error}"))?;
    let mut addresses: Vec<std::net::SocketAddr> = resolved.collect();
    if addresses.is_empty() {
        return Err("Adresse nicht gefunden".to_string());
    }
    // IPv4 zuerst: ohne funktionierende IPv6-Route würde sonst jede Adresse
    // ihr Zeitlimit verbrauchen, bevor der erreichbare Eintrag dran ist.
    addresses.sort_by_key(|address| !address.is_ipv4());

    let mut last_error = "Verbindung fehlgeschlagen".to_string();
    for address in addresses {
        match tokio::time::timeout(CONNECT_BUDGET, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(error)) => last_error = error.to_string(),
            Err(_) => last_error = "Zeitüberschreitung".to_string(),
        }
    }
    Err(last_error)
}

/// Liest die Status-Antwort: Länge, Paket-ID, JSON-String.
async fn read_status<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String, String> {
    let length = read_varint(reader).await?;
    if length <= 0 || length > 4 * 1024 * 1024 {
        return Err("Ungültige Antwort".to_string());
    }
    let mut body = vec![0u8; length as usize];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|error| error.to_string())?;

    let mut cursor = 0usize;
    let _packet_id = read_body_varint(&body, &mut cursor)?;
    let json_len = read_body_varint(&body, &mut cursor)? as usize;
    let end = (cursor + json_len).min(body.len());
    Ok(String::from_utf8_lossy(&body[cursor..end]).to_string())
}

fn motd(status: &Value) -> String {
    match status.get("description") {
        Some(Value::String(text)) => text.clone(),
        Some(value) => {
            let mut text = value
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(extra) = value.get("extra").and_then(Value::as_array) {
                for part in extra {
                    if let Some(part) = part.get("text").and_then(Value::as_str) {
                        text.push_str(part);
                    }
                }
            }
            text
        }
        None => String::new(),
    }
}

fn write_varint(out: &mut Vec<u8>, mut value: i32) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

async fn read_varint<R: AsyncRead + Unpin>(reader: &mut R) -> Result<i32, String> {
    let mut result = 0i32;
    for shift in 0..5 {
        let byte = reader.read_u8().await.map_err(|error| error.to_string())?;
        result |= ((byte & 0x7F) as i32) << (shift * 7);
        if byte & 0x80 == 0 {
            return Ok(result);
        }
    }
    Err("VarInt zu lang".to_string())
}

fn read_body_varint(body: &[u8], cursor: &mut usize) -> Result<i32, String> {
    let mut value = 0i32;
    for shift in 0..5 {
        let byte = *body.get(*cursor).ok_or("Antwort zu kurz")?;
        *cursor += 1;
        value |= ((byte & 0x7F) as i32) << (shift * 7);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("VarInt zu lang".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_uses_the_smallest_form() {
        let mut small = Vec::new();
        write_varint(&mut small, 127);
        assert_eq!(small, vec![0x7F]);

        let mut large = Vec::new();
        write_varint(&mut large, 255);
        assert_eq!(large, vec![0xFF, 0x01]);
    }

    #[test]
    fn splits_hosts_ports_and_ipv6() {
        assert_eq!(
            split_address("play.example.com"),
            Target {
                host: "play.example.com".to_string(),
                port: 25565,
                explicit_port: false,
            }
        );
        assert_eq!(
            split_address(" 1.2.3.4:25566 "),
            Target {
                host: "1.2.3.4".to_string(),
                port: 25566,
                explicit_port: true,
            }
        );
        assert_eq!(
            split_address("[::1]:25567"),
            Target {
                host: "::1".to_string(),
                port: 25567,
                explicit_port: true,
            }
        );
        assert_eq!(
            split_address("::1"),
            Target {
                host: "::1".to_string(),
                port: 25565,
                explicit_port: false,
            }
        );
    }

    #[test]
    fn takes_the_srv_record_with_the_lowest_priority() {
        let answer = json!({
            "Status": 0,
            "Answer": [
                { "name": "_minecraft._tcp.example.com", "type": 33, "data": "10 5 25566 backup.example.com." },
                { "name": "_minecraft._tcp.example.com", "type": 33, "data": "0 5 25565 play.example.com." },
                { "name": "_minecraft._tcp.example.com", "type": 33, "data": "0 1 25567 slow.example.com." },
                { "name": "_minecraft._tcp.example.com", "type": 5, "data": "play.example.com." }
            ]
        });
        assert_eq!(
            parse_srv_answer(&answer),
            Some(("play.example.com".to_string(), 25565))
        );
    }

    #[test]
    fn ignores_missing_or_unavailable_srv_records() {
        assert_eq!(parse_srv_answer(&json!({ "Status": 3 })), None);
        assert_eq!(
            parse_srv_answer(&json!({
                "Answer": [{ "type": 33, "data": "0 0 0 ." }]
            })),
            None
        );
    }
}
