// Optional Discord desktop IPC. Only public catalogue titles may leave the player.
use super::{Duration, Entry, Instant, PlaybackPhase, State};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::io::AsRawHandle,
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;
// Discord application identifier. Rich Presence uses no bot token or client secret.
const CLIENT: &str = match option_env!("SONDLE_DISCORD_CLIENT_ID") {
    Some(v) if !v.is_empty() => v,
    _ => "1582413211167097013",
};
pub(super) fn ready() -> bool {
    CLIENT.parse::<u64>().is_ok_and(|id| id > 0)
}
fn send(pipe: &mut File, op: u32, data: Value) -> io::Result<()> {
    let json = data.to_string();
    pipe.write_all(&op.to_le_bytes())?;
    pipe.write_all(&(json.len() as u32).to_le_bytes())?;
    pipe.write_all(json.as_bytes())
}
fn handshake(pipe: &mut File) -> io::Result<()> {
    send(pipe, 0, json!({"v":1,"client_id":CLIENT}))?;
    let start = Instant::now();
    let mut buf = Vec::new();
    while start.elapsed() < Duration::from_secs(2) {
        let mut available = 0;
        // SAFETY: borrowed handle stays valid throughout the query. No buffer is passed.
        if unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if available > 0 {
            if available > 16384 || buf.len() + available as usize > 16384 {
                break;
            }
            let n = buf.len();
            buf.resize(n + available as usize, 0);
            pipe.read_exact(&mut buf[n..])?;
            if buf.len() >= 8 {
                let len = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
                if len <= buf.len() - 8 {
                    if buf[..4] == 1_u32.to_le_bytes()
                        && serde_json::from_slice::<Value>(&buf[8..8 + len])
                            .is_ok_and(|v| v["evt"] == "READY")
                    {
                        return Ok(());
                    }
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(io::ErrorKind::InvalidData.into())
}
fn activity(v: Value, nonce: u64) -> Value {
    json!({"cmd":"SET_ACTIVITY","args":{"pid":std::process::id(),"activity":v},"nonce":nonce.to_string()})
}
fn run(rx: mpsc::Receiver<Value>) -> io::Result<()> {
    let mut file = (0..10)
        .find_map(|n| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(format!(r"\\.\pipe\discord-ipc-{n}"))
                .ok()
        })
        .ok_or(io::ErrorKind::NotFound)?;
    handshake(&mut file)?;
    let mut nonce = 0;
    while let Ok(v) = rx.recv() {
        nonce += 1;
        send(&mut file, 1, activity(v, nonce))?;
        let mut scratch = [0; 4096];
        let mut available = 0;
        // SAFETY: the file is exclusively owned by this worker, with a valid out pointer.
        if unsafe {
            PeekNamedPipe(
                file.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        } == 0
        {
            break;
        }
        if available > 0 {
            file.read_exact(&mut scratch[..available.min(4096) as usize])?;
        }
    }
    send(&mut file, 1, activity(Value::Null, nonce + 1))
}
#[derive(Default)]
pub(super) struct Presence {
    pub enabled: bool,
    tx: Option<mpsc::SyncSender<Value>>,
    last: Option<Instant>,
    key: Option<(String, bool)>,
}
impl State {
    pub(super) fn tick_presence(&mut self) {
        let p = &mut self.presence;
        let current = self.snapshot.as_ref().and_then(|s| {
            if !p.enabled
                || self.fixture
                || self.downloads.offline
                || !matches!(s.phase, PlaybackPhase::Playing | PlaybackPhase::Paused)
            {
                return None;
            }
            let i = s.list.current.as_ref()?;
            let Entry::External(id) = &i.entry else {
                return None;
            };
            Some((i, id, s))
        });
        let Some((i, id, s)) = current else {
            p.tx = None;
            p.key = None;
            return;
        };
        let paused = matches!(s.phase, PlaybackPhase::Paused);
        if let Some(last) = p.last
            && (last.elapsed() < Duration::from_secs(4)
                || (last.elapsed() < Duration::from_secs(30)
                    && p.key.as_ref().is_some_and(|(k, b)| k == id && *b == paused)))
        {
            return;
        }
        p.last = Some(Instant::now());
        p.key = Some((id.clone(), paused));
        let short = |t: &str| t.chars().take(96).collect::<String>();
        let mut data = json!({"type":2,"details":short(&i.title),"state":if paused{format!("Paused · {}",short(&i.subtitle))}else{short(&i.subtitle)}});
        let album = self
            .known
            .iter()
            .find(|r| r.item.entry == i.entry && !r.album.is_empty())
            .map_or_else(|| "Sondle".to_owned(), |r| short(&r.album));
        data["assets"] = json!({"large_image":"sondle","large_text":album});
        if !paused {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            data["timestamps"] = json!({"start":now.saturating_sub(s.played_ms/1000)});
        }
        let tx = p.tx.get_or_insert_with(|| {
            let (tx, rx) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let _ = run(rx);
            });
            tx
        });
        if tx.try_send(data).is_err() {
            p.tx = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clear_uses_same_local_process() {
        let v = activity(Value::Null, 9);
        assert_eq!(v["args"]["pid"], std::process::id());
        assert!(v["args"]["activity"].is_null());
        assert_eq!(v["nonce"], "9");
    }
}
