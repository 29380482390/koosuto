use serde_json::json;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct PresenceUpdate {
    pub details: String,
    pub state: String,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub start_timestamp: Option<u64>,
}

struct RpcInner {
    #[cfg(unix)]
    stream: Option<std::os::unix::net::UnixStream>,
    #[cfg(windows)]
    stream: Option<std::fs::File>,
    connected_client_id: Option<String>,
    nonce: u64,
}

#[derive(Clone)]
pub struct DiscordRpcManager {
    inner: Arc<Mutex<RpcInner>>,
}

impl Default for DiscordRpcManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordRpcManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RpcInner {
                stream: None,
                connected_client_id: None,
                nonce: 1,
            })),
        }
    }

    /// Update Discord Rich Presence (non-fatal if Discord isn't running).
    /// Returns a short human status string for optional UI feedback.
    pub fn set_activity(&self, client_id: &str, presence: &PresenceUpdate) -> String {
        let cid = client_id.trim();
        if cid.is_empty() || !cid.chars().all(|c| c.is_ascii_digit()) {
            self.clear_and_disconnect();
            return "Set a numeric Discord Application ID in Settings to activate.".to_string();
        }

        let Ok(mut guard) = self.inner.lock() else {
            return "Discord RPC unavailable".to_string();
        };

        if guard.connected_client_id.as_deref() != Some(cid) {
            guard.stream = None;
            guard.connected_client_id = None;
        }

        if guard.stream.is_none() {
            match open_and_handshake(cid) {
                Ok(s) => {
                    guard.stream = Some(s);
                    guard.connected_client_id = Some(cid.to_string());
                }
                Err(msg) => {
                    return msg;
                }
            }
        }

        guard.nonce += 1;
        let nonce = guard.nonce.to_string();
        let payload = build_set_activity_payload(std::process::id(), presence, &nonce);

        if let Some(stream) = guard.stream.as_mut() {
            if write_ipc_frame(stream, 1, &payload).is_ok() {
                let _ = read_ipc_frame_nonblocking(stream);
                return "Connected to Discord".to_string();
            }
        }

        // Socket died (Discord restarted) — drop handle so next update reconnects cleanly
        guard.stream = None;
        guard.connected_client_id = None;
        "Discord disconnected".to_string()
    }

    pub fn clear(&self) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        if guard.stream.is_some() {
            guard.nonce += 1;
            let nonce = guard.nonce.to_string();
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": std::process::id(),
                    "activity": serde_json::Value::Null
                },
                "nonce": nonce
            })
            .to_string();
            if let Some(stream) = guard.stream.as_mut() {
                let _ = write_ipc_frame(stream, 1, &payload);
                let _ = read_ipc_frame_nonblocking(stream);
            }
        }
    }

    pub fn clear_and_disconnect(&self) {
        self.clear();
        if let Ok(mut guard) = self.inner.lock() {
            guard.stream = None;
            guard.connected_client_id = None;
        }
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn build_set_activity_payload(pid: u32, p: &PresenceUpdate, nonce: &str) -> String {
    let mut activity = serde_json::Map::new();
    activity.insert("details".into(), json!(truncate_str(&p.details, 128)));
    activity.insert("state".into(), json!(truncate_str(&p.state, 128)));

    if let Some(ts) = p.start_timestamp {
        activity.insert("timestamps".into(), json!({ "start": ts }));
    }

    let mut assets = serde_json::Map::new();
    if let Some(img) = p
        .large_image
        .as_deref()
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
    {
        assets.insert("large_image".into(), json!(img));
    }
    if let Some(txt) = p.large_text.as_deref().filter(|s| !s.is_empty()) {
        assets.insert("large_text".into(), json!(truncate_str(txt, 128)));
    }
    if !assets.is_empty() {
        activity.insert("assets".into(), serde_json::Value::Object(assets));
    }

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": serde_json::Value::Object(activity)
        },
        "nonce": nonce
    })
    .to_string()
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn encode_ipc_frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut buf = Vec::with_capacity(8 + bytes.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf
}

fn write_ipc_frame<W: Write>(writer: &mut W, opcode: u32, payload: &str) -> std::io::Result<()> {
    let frame = encode_ipc_frame(opcode, payload);
    writer.write_all(&frame)?;
    writer.flush()
}

fn read_ipc_frame_nonblocking<R: Read>(reader: &mut R) -> std::io::Result<String> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header)?;
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 256 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Oversized Discord IPC frame",
        ));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(String::from_utf8_lossy(&body).to_string())
}

#[cfg(unix)]
fn open_and_handshake(client_id: &str) -> Result<std::os::unix::net::UnixStream, String> {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::time::Duration;

    let mut dirs = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                let base = PathBuf::from(v);
                dirs.push(base.clone());
                // Flatpak / Snap Discord socket subdirectories on Linux
                dirs.push(base.join("app/com.discordapp.Discord"));
                dirs.push(base.join("app/dev.vencord.Vesktop"));
                dirs.push(base.join("snap.discord"));
            }
        }
    }
    dirs.push(PathBuf::from("/tmp"));

    for dir in dirs {
        for i in 0..10 {
            let sock = dir.join(format!("discord-ipc-{i}"));
            if !sock.exists() {
                continue;
            }
            if let Ok(mut stream) = UnixStream::connect(&sock) {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(600)));
                let handshake = json!({ "v": 1, "client_id": client_id }).to_string();
                if write_ipc_frame(&mut stream, 0, &handshake).is_ok() {
                    let _ = read_ipc_frame_nonblocking(&mut stream);
                    return Ok(stream);
                }
            }
        }
    }

    Err("Discord is not running locally".to_string())
}

#[cfg(windows)]
fn open_and_handshake(client_id: &str) -> Result<std::fs::File, String> {
    use std::fs::OpenOptions;

    for i in 0..10 {
        let pipe = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&pipe) {
            let handshake = json!({ "v": 1, "client_id": client_id }).to_string();
            if write_ipc_frame(&mut file, 0, &handshake).is_ok() {
                let _ = read_ipc_frame_nonblocking(&mut file);
                return Ok(file);
            }
        }
    }

    Err("Discord is not running locally".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_discord_ipc_frame_header_and_payload() {
        let frame = encode_ipc_frame(1, r#"{"ok":true}"#);
        assert_eq!(&frame[0..4], &1u32.to_le_bytes());
        assert_eq!(&frame[4..8], &(11u32).to_le_bytes());
        assert_eq!(&frame[8..], br#"{"ok":true}"#);
    }

    #[test]
    fn builds_activity_payload_with_cover_url_only_for_https() {
        let p = PresenceUpdate {
            details: "Fool Night".into(),
            state: "Ch. 1 · Page 7 / 40".into(),
            large_image: Some("https://s4.anilist.co/cover.jpg".into()),
            large_text: Some("Koosuto".into()),
            start_timestamp: Some(1_700_000_000),
        };
        let raw = build_set_activity_payload(42, &p, "1");
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["cmd"], "SET_ACTIVITY");
        assert_eq!(parsed["args"]["activity"]["details"], "Fool Night");
        assert_eq!(
            parsed["args"]["activity"]["assets"]["large_image"],
            "https://s4.anilist.co/cover.jpg"
        );
    }
}
