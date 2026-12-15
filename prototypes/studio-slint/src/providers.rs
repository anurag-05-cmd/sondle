// Read-only desktop OAuth. Only the authorization response travels over loopback.
use super::super::accounts;
use super::{Duration, Entry, Instant, Item, Loaded, Outcome, Row, Source, Track, catalog, clean};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::{
    Url,
    blocking::{Client, RequestBuilder},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Provider {
    Spotify,
    YouTube,
}
use Provider::*;

pub(super) struct Choice {
    pub name: String,
    pub id: String,
    pub provider: Provider,
    pub count: Option<u64>,
}
pub(super) fn spotify_id(input: &str) -> Option<String> {
    let input = input.trim();
    if input.len() > 2048 || input.chars().any(char::is_control) {
        return None;
    }
    let id = if let Some(s) = input.strip_prefix("spotify:playlist:") {
        s.to_owned()
    } else {
        let u = Url::parse(input).ok()?;
        if u.scheme() != "https"
            || u.host_str() != Some("open.spotify.com")
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return None;
        }
        let path = u.path().trim_matches('/').split('/').collect::<Vec<_>>();
        match path.as_slice() {
            ["playlist", id] => id.to_string(),
            [locale, "playlist", id] if locale.starts_with("intl-") => id.to_string(),
            _ => return None,
        }
    };
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
}

fn random() -> Outcome<String> {
    let mut b = [0; 32];
    getrandom::fill(&mut b).map_err(|_| "Windows randomness unavailable.")?;
    Ok(B64.encode(b))
}
fn callback(line: &str, state: &str, path: &str) -> Option<Outcome<String>> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let target = parts.next()?;
    if target.split_once('?')?.0 != path {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    let one = |key: &str| {
        let mut it = url.query_pairs().filter(|(k, _)| k == key);
        let value = it.next()?.1.into_owned();
        it.next().is_none().then_some(value)
    };
    if one("state")? != state {
        return None;
    }
    Some(if one("error").is_some() {
        Err("Permission declined.")
    } else {
        one("code")
            .filter(|c| !c.is_empty())
            .ok_or("Missing authorization code.")
    })
}
fn wait(listener: TcpListener, state: &str, path: &str, stop: &AtomicBool) -> Outcome<String> {
    listener
        .set_nonblocking(true)
        .map_err(|_| "Cannot listen for sign-in.")?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(180) && !stop.load(Ordering::Relaxed) {
        let (mut socket, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(_) => return Err("Sign-in listener failed."),
        };
        let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = socket.set_write_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0u8; 8192];
        let mut n = 0;
        while n < buf.len() && !buf[..n].contains(&b'\n') {
            match socket.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(m) => n += m,
            }
        }
        let line = std::str::from_utf8(&buf[..n]).unwrap_or_default();
        let answer = callback(line, state, path);
        let text = match answer {
            Some(Ok(_)) => "Authorization received. Return to Sondle to finish connecting.",
            Some(Err(_)) => "Sign-in declined. Return to Sondle.",
            None => "This request does not match a pending sign-in.",
        };
        let _ = write!(
            socket,
            "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        );
        if let Some(r) = answer {
            return r;
        }
    }
    Err("Sign-in cancelled or timed out. Try again.")
}
fn request(req: RequestBuilder) -> Outcome<Value> {
    let response = req
        .send()
        .map_err(|_| "Cannot reach the provider. Check your connection.")?;
    match response.status().as_u16() {
        200..=299 => {}
        400 | 401 => return Err("Sign-in expired or client rejected. Disconnect and reconnect."),
        403 => {
            return Err(
                "Access denied. Check the app’s test users, quota and playlist permissions.",
            );
        }
        404 => return Err("Playlist not found or private."),
        429 => return Err("Provider rate limit. Try again later."),
        _ => return Err("Provider unavailable. Try again later."),
    }
    let mut bytes = Vec::new();
    response
        .take(2_097_153)
        .read_to_end(&mut bytes)
        .map_err(|_| "Interrupted response.")?;
    if bytes.len() > 2_097_152 {
        return Err("Provider page too large.");
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid provider response.")
}
fn config(key: &str, built: Option<&str>) -> String {
    std::env::var(key)
        .ok()
        .or_else(|| built.map(str::to_owned))
        .unwrap_or_default()
        .trim()
        .to_owned()
}
impl Provider {
    fn app_target(self) -> &'static str {
        match self {
            Spotify => "Sondle/Clients/Spotify",
            YouTube => "Sondle/Clients/GoogleDesktop",
        }
    }
    fn local(self) -> Option<(String, String)> {
        accounts::read(self.app_target()).and_then(|v| serde_json::from_slice(&v).ok())
    }
    pub(super) fn configured(self) -> bool {
        !self.client().is_empty() && (self == Spotify || !self.secret().is_empty())
    }
    pub(super) fn configure(self, client: &str, secret: &str) -> Outcome<()> {
        let client = client.trim();
        let secret = if self == Spotify { "" } else { secret.trim() };
        if self == Spotify && (client.len() != 32 || !client.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Use the 32-character Spotify client ID.");
        }
        if self == YouTube
            && (!client.ends_with(".apps.googleusercontent.com") || secret.is_empty())
        {
            return Err("Enter both Google Desktop credentials.");
        }
        let bytes = serde_json::to_vec(&(client, secret)).map_err(|_| "Invalid credentials.")?;
        if !accounts::store(self.app_target(), &bytes) {
            return Err("Windows could not save the credentials.");
        }
        Ok(())
    }
    fn secret(self) -> String {
        self.local()
            .map(|v| v.1)
            .unwrap_or_else(|| config("SONDLE_GOOGLE_CLIENT_SECRET", None))
    }
    fn client(self) -> String {
        if let Some((id, _)) = self.local() {
            return id;
        }
        match self {
            Spotify => config(
                "SONDLE_SPOTIFY_CLIENT_ID",
                option_env!("SONDLE_SPOTIFY_CLIENT_ID"),
            ),
            YouTube => config(
                "SONDLE_GOOGLE_CLIENT_ID",
                option_env!("SONDLE_GOOGLE_CLIENT_ID"),
            ),
        }
    }
    fn vault(self) -> String {
        format!(
            "Sondle/{}/{:x}",
            if self == Spotify {
                "Spotify"
            } else {
                "YouTube"
            },
            Sha256::digest(self.client())
        )
    }
    pub(super) fn connected(self) -> bool {
        accounts::read(&self.vault()).is_some()
    }
    pub(super) fn disconnect(self) {
        accounts::forget(&self.vault());
        if !self.connected() {
            accounts::forget(self.app_target())
        }
    }
    fn grant(self, client: &Client, stop: &AtomicBool) -> Outcome<String> {
        let id = self.client();
        if id.is_empty() {
            return Err(if self == Spotify {
                "Spotify needs a registered client. Set SONDLE_SPOTIFY_CLIENT_ID and restart."
            } else {
                "YouTube needs a Google Desktop client. Configure the client ID and secret, then restart."
            });
        }
        let (auth, token, scope, path) = match self {
            Spotify => (
                "https://accounts.spotify.com/authorize",
                "https://accounts.spotify.com/api/token",
                "playlist-read-private playlist-read-collaborative",
                "/callback",
            ),
            YouTube => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://www.googleapis.com/auth/youtube.readonly",
                "/",
            ),
        };
        let vault = self.vault();
        let refresh = accounts::read(&vault).and_then(|b| String::from_utf8(b).ok());
        let mut body = vec![("client_id", id.clone())];
        if self == YouTube {
            let secret = self.secret();
            if secret.is_empty() {
                return Err(
                    "Provide the Google Desktop client secret in SONDLE_GOOGLE_CLIENT_SECRET.",
                );
            }
            body.push(("client_secret", secret));
        }
        if let Some(refresh) = &refresh {
            body.extend([
                ("grant_type", "refresh_token".into()),
                ("refresh_token", refresh.clone()),
            ]);
        } else {
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .map_err(|_| "Cannot open local sign-in listener.")?;
            let addr = listener
                .local_addr()
                .map_err(|_| "Cannot read local address.")?;
            let redirect = format!("http://{addr}{path}");
            let verifier = random()?;
            let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
            let state = random()?;
            let mut url = Url::parse(auth).map_err(|_| "Invalid authorization address.")?;
            url.query_pairs_mut().extend_pairs([
                ("client_id", id.as_str()),
                ("response_type", "code"),
                ("redirect_uri", &redirect),
                ("scope", scope),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ]);
            if self == YouTube {
                url.query_pairs_mut()
                    .extend_pairs([("access_type", "offline"), ("prompt", "consent")]);
            }
            if !accounts::browser(url.as_str()) {
                return Err("Set a default browser to sign in.");
            }
            let code = wait(listener, &state, path, stop)?;
            body.extend([
                ("grant_type", "authorization_code".into()),
                ("code", code),
                ("redirect_uri", redirect),
                ("code_verifier", verifier),
            ]);
        }
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let v = request(client.post(token).form(&body))?;
        let access = v["access_token"]
            .as_str()
            .ok_or("No access token returned.")?;
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        if let Some(next) = v["refresh_token"].as_str() {
            if !accounts::store(&vault, next.as_bytes()) {
                return Err("Unable to save connection in Windows Credential Manager.");
            }
        } else if refresh.is_none() {
            return Err("No offline access granted. Reconnect the app.");
        }
        Ok(access.to_owned())
    }
}
fn spotify_row(v: &Value) -> Row {
    let t = v.get("item").unwrap_or(&v["track"]);
    let track = (|| {
        if t["type"] != "track" || t["is_local"] == true || t["is_playable"] == false {
            return None;
        }
        Some(Track {
            track_name: clean(t["name"].as_str()?, 160),
            artist_name: clean(t["artists"][0]["name"].as_str()?, 160),
            album_name: t["album"]["name"].as_str().map(|s| clean(s, 160)),
        })
    })();
    Row { track, video: None }
}
fn youtube_row(v: &Value) -> Option<Item> {
    let id = v["snippet"]["resourceId"]["videoId"].as_str()?;
    let title = clean(v["snippet"]["title"].as_str()?, 160);
    if !catalog::valid_id(id)
        || title.is_empty()
        || matches!(title.as_str(), "Deleted video" | "Private video")
    {
        return None;
    }
    Some(Item {
        entry: Entry::External(id.to_owned()),
        title,
        subtitle: clean(
            v["snippet"]["videoOwnerChannelTitle"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches(" - Topic"),
            160,
        ),
        artwork: None,
        duration_ms: None,
    })
}

pub(super) fn load(
    p: Provider,
    selection: Option<(String, String)>,
    stop: &AtomicBool,
) -> Outcome<Loaded> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "Network unavailable.")?;
    let token = p.grant(&client, stop)?;
    let get = |url: &str| client.get(url).bearer_auth(&token);
    let mut name = String::new();
    let base = match (p, selection) {
        (Spotify, None) => "https://api.spotify.com/v1/me/playlists".to_string(),
        (YouTube, None) => {
            "https://www.googleapis.com/youtube/v3/playlists?part=snippet,contentDetails&mine=true"
                .to_string()
        }
        (Spotify, Some((id, label))) => {
            let base = format!("https://api.spotify.com/v1/playlists/{id}");
            name = if label.is_empty() {
                let meta = request(get(&base).query(&[("fields", "name")]))?;
                clean(meta["name"].as_str().unwrap_or("Spotify playlist"), 48)
            } else {
                label
            };
            format!("{base}/items")
        }
        (YouTube, Some((id, label))) => {
            name = label;
            format!(
                "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet&playlistId={id}"
            )
        }
    };
    let mut choices = Vec::new();
    let mut tracks = Vec::new();
    let mut videos = Vec::new();
    let mut offset = 0;
    let mut page_token = String::new();
    let browse = base.ends_with("/me/playlists") || base.ends_with("&mine=true");
    for _ in 0..20 {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let req = match p {
            Spotify => get(&base).query(&[("limit", 50), ("offset", offset)]),
            YouTube => {
                let req = get(&base).query(&[("maxResults", 50)]);
                if page_token.is_empty() {
                    req
                } else {
                    req.query(&[("pageToken", &page_token)])
                }
            }
        };
        let v = request(req)?;
        let rows = v["items"].as_array().ok_or("Provider returned no list.")?;
        for r in rows {
            if browse {
                let Some(id) = r["id"].as_str().filter(|id| {
                    !id.is_empty()
                        && id.len() <= 128
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                }) else {
                    continue;
                };
                let title = if p == Spotify {
                    &r["name"]
                } else {
                    &r["snippet"]["title"]
                };
                let count = r["items"]["total"]
                    .as_u64()
                    .or_else(|| r["tracks"]["total"].as_u64())
                    .or_else(|| r["contentDetails"]["itemCount"].as_u64());
                choices.push(Choice {
                    provider: p,
                    id: id.to_owned(),
                    name: clean(title.as_str().unwrap_or("Playlist"), 48),
                    count,
                });
            } else if p == Spotify {
                tracks.push(spotify_row(r))
            } else if let Some(item) = youtube_row(r) {
                videos.push(item)
            }
        }
        offset += rows.len();
        page_token = v["nextPageToken"].as_str().unwrap_or_default().to_owned();
        if (p == Spotify && v["next"].is_null()) || (p == YouTube && page_token.is_empty()) {
            return if browse {
                if choices.is_empty() {
                    Err("No accessible playlists found.")
                } else {
                    Ok(Loaded::Choices(choices))
                }
            } else if p == Spotify {
                if tracks.is_empty() {
                    Err("This playlist is empty.")
                } else {
                    Ok(Loaded::Lists(vec![Source {
                        name,
                        items: tracks,
                    }]))
                }
            } else {
                Ok(Loaded::Videos(name, videos, offset))
            };
        }
    }
    Err("Over 1,000 entries. Choose a smaller list.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playlist_input_and_callback() {
        let id = "0123456789abcdefghijAB";
        for input in [
            format!("spotify:playlist:{id}"),
            format!("https://open.spotify.com/intl-in/playlist/{id}?si=x"),
        ] {
            assert_eq!(spotify_id(&input).as_deref(), Some(id));
        }
        assert!(
            spotify_id(&format!(
                "https://open.spotify.com.example.org/playlist/{id}"
            ))
            .is_none()
        );
        assert!(callback("GET /?code=x&state=bad HTTP/1.1", "good", "/").is_none());
        assert!(callback("GET /?code=x&state=a&state=b HTTP/1.1", "a", "/").is_none());
        assert_eq!(
            callback(
                "GET /callback?state=a&code=x%2By HTTP/1.1",
                "a",
                "/callback"
            ),
            Some(Ok("x+y".into()))
        );
        assert!(matches!(
            callback("GET /?state=a&error=denied HTTP/1.1", "a", "/"),
            Some(Err(_))
        ));
    }
    #[test]
    fn loopback_ignores_unrelated_navigation_and_finishes() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            wait(listener, "state", "/callback", &AtomicBool::new(false))
        });
        for path in [
            "/favicon.ico",
            "/callback?state=wrong&code=bad",
            "/callback?state=state&code=ok",
        ] {
            let mut socket = std::net::TcpStream::connect(addr).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(socket, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
            let mut answer = String::new();
            socket.read_to_string(&mut answer).unwrap();
            assert!(answer.contains("no-store"));
        }
        assert_eq!(worker.join().unwrap(), Ok("ok".into()));
    }
    #[test]
    fn metadata_only() {
        let row = serde_json::json!({"type":"track","name":"One","artists":[{"name":"A"}]});
        for key in ["item", "track"] {
            assert_eq!(
                spotify_row(&serde_json::json!({(key):row}))
                    .track
                    .unwrap()
                    .track_name,
                "One"
            );
        }
        assert!(spotify_row(&Value::Null).track.is_none());
        assert!(youtube_row(&serde_json::json!({"snippet":{"resourceId":{"videoId":"AAAAAAAAAAA"},"title":"Private video"}})).is_none());
    }
}
