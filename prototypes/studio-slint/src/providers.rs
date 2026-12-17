// Read-only desktop OAuth. Only the authorization response travels over loopback.
use super::super::accounts;
use super::{Duration, Instant, Loaded, Outcome, Row, Source, catalog, clean};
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
    YouTube,
}
use Provider::*;

pub(super) enum Selection {
    Playlist(String),
    Likes,
}

pub(super) struct Choice {
    pub name: String,
    pub selection: Selection,
    pub provider: Provider,
    pub count: Option<u64>,
}
pub(in super::super) fn random() -> Outcome<String> {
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
    if one("state")? != state
        || url.fragment().is_some()
        || url
            .query_pairs()
            .filter(|(k, _)| k == "error" || k == "code")
            .count()
            != 1
    {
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
pub(in super::super) fn wait(
    listener: TcpListener,
    state: &str,
    path: &str,
    stop: &AtomicBool,
) -> Outcome<String> {
    listener
        .set_nonblocking(true)
        .map_err(|_| "Cannot listen for sign-in.")?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) && !stop.load(Ordering::Relaxed) {
        let (mut socket, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(_) => return Err("Sign-in listener failed."),
        };
        // Winsock can inherit the listener's nonblocking mode. Consume all
        // headers before closing so a fragmented GET cannot trigger a reset.
        if socket.set_nonblocking(false).is_err()
            || socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .is_err()
            || socket
                .set_write_timeout(Some(Duration::from_secs(2)))
                .is_err()
        {
            continue;
        }
        let mut buf = [0u8; 8192];
        let mut n = 0usize;
        let accepted = Instant::now();
        let mut complete = false;
        while n < buf.len()
            && accepted.elapsed() < Duration::from_secs(3)
            && !stop.load(Ordering::Relaxed)
        {
            let from = n.saturating_sub(3);
            match socket.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(m) => n += m,
            }
            if buf[from..n].windows(4).any(|part| part == b"\r\n\r\n") {
                complete = true;
                break;
            }
        }
        if !complete || stop.load(Ordering::Relaxed) {
            continue;
        }
        let answer = std::str::from_utf8(&buf[..n])
            .ok()
            .and_then(|headers| headers.lines().next())
            .and_then(|line| callback(line, state, path));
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
const NOT_FOUND: &str = "Item not found, private or unavailable.";
const EXPIRED: &str = "Authorization has expired. Connect again.";
const UNAUTHORIZED: &str = "Provider rejected the access token. Disconnect and sign in again.";
fn request(req: RequestBuilder) -> Outcome<Value> {
    let response = req
        .send()
        .map_err(|_| "Cannot reach the provider. Check your connection.")?;
    let status = response.status().as_u16();
    match status {
        200..=299 => {}
        400 | 401 => {
            let mut body = Vec::new();
            let _ = response.take(8192).read_to_end(&mut body);
            let error = serde_json::from_slice::<Value>(&body).unwrap_or_default();
            return Err(match error["error"].as_str() {
                Some("invalid_grant") => EXPIRED,
                Some("invalid_client" | "unauthorized_client") => {
                    "Provider rejected this app registration. Check the approved desktop client."
                }
                Some("invalid_scope") => "This app has not been approved for the requested scope.",
                _ if status == 401 => UNAUTHORIZED,
                _ => "Provider rejected the request. Check application access.",
            });
        }
        403 => {
            return Err(
                "YouTube denied this read. Check playlist access, API enablement and quota.",
            );
        }
        404 => return Err(NOT_FOUND),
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
// Only preconfigured public client IDs ship with Sondle. Preview 7 users
// can still use a client previously saved in Windows until they disconnect.
impl Provider {
    fn app_target(self) -> &'static str {
        match self {
            YouTube => "SondleAudioV2/Clients/GoogleDesktop",
        }
    }
    fn local(self) -> Option<(String, String)> {
        accounts::read(self.app_target()).and_then(|v| serde_json::from_slice(&v).ok())
    }
    pub(super) fn configured(self) -> bool {
        option_env!("SONDLE_GOOGLE_REVIEWED") == Some("true")
            && option_env!("SONDLE_GOOGLE_CLIENT_ID")
                .is_some_and(|v| !v.trim().is_empty() && v.trim() == self.client())
    }
    fn client(self) -> String {
        if let Some((id, _)) = self.local() {
            return id;
        }
        option_env!("SONDLE_GOOGLE_CLIENT_ID")
            .unwrap_or_default()
            .trim()
            .to_owned()
    }
    fn vault(self) -> String {
        // Retain the old public identifier solely to locate and forget an existing credential.
        let id = self.client();
        let key = if id.is_empty() {
            "542928874401-kf2d8qki3vgblmn6kb8v3033itst2510.apps.googleusercontent.com"
        } else {
            &id
        };
        format!("SondleAudioV2/YouTube/{:x}", Sha256::digest(key))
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
        let vault = self.vault();
        let saved = accounts::read(&vault).and_then(|b| String::from_utf8(b).ok());
        let refresh = saved.as_deref();
        let auth = self.exchange(client, stop, refresh);
        if auth == Err(EXPIRED) && refresh.is_some() && !stop.load(Ordering::Relaxed) {
            accounts::forget(&vault);
            return self.exchange(client, stop, None);
        }
        auth
    }
    fn exchange(
        self,
        client: &Client,
        stop: &AtomicBool,
        refresh: Option<&str>,
    ) -> Outcome<String> {
        let id = self.client();
        if !self.configured() {
            return Err("Account connection is unavailable in this build.");
        }
        let (auth, token, scope, path) = match self {
            YouTube => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://www.googleapis.com/auth/youtube.readonly",
                "/",
            ),
        };
        let vault = self.vault();
        let mut body = vec![("client_id", id.clone())];
        if let Some((_, secret)) = self.local()
            && !secret.is_empty()
        {
            body.push(("client_secret", secret));
        }
        if let Some(refresh) = refresh {
            body.extend([
                ("grant_type", "refresh_token".into()),
                ("refresh_token", refresh.to_owned()),
            ]);
        } else {
            let port = 0;
            let listener = TcpListener::bind(("127.0.0.1", port))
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
            url.query_pairs_mut().extend_pairs([
                ("access_type", "offline"),
                ("prompt", "select_account consent"),
            ]);
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled.");
            }
            if !accounts::browser(url.as_str()) {
                return Err("Set a default browser to sign in.");
            }
            let code = wait(listener, &state, path, stop).map_err(|reason| {
                if matches!(reason, "Permission declined." | "Sign-in cancelled or timed out. Try again.") {
                    "Google sign-in did not finish. Unverified apps may be limited to testers. Paste a public or unlisted playlist instead."
                } else { reason }
            })?;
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
        if let Some(granted) = v["scope"].as_str()
            && !scope
                .split_whitespace()
                .all(|s| granted.split_whitespace().any(|g| g == s))
        {
            return Err("Permission missing. Reconnect and allow read access.");
        }
        let access = v["access_token"]
            .as_str()
            .filter(|token| !token.trim().is_empty() && token.len() <= 8192)
            .ok_or("No access token returned.")?;
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        if let Some(next) = v["refresh_token"].as_str().filter(|v| !v.trim().is_empty()) {
            if !accounts::store(&vault, next.as_bytes()) {
                return Err("Unable to save connection in Windows Credential Manager.");
            }
        } else if refresh.is_none() {
            return Err("No offline access granted. Reconnect the app.");
        }
        Ok(access.to_owned())
    }
}
fn youtube_row(v: &Value, liked: bool) -> Row {
    // Connected API results are transient. A user must separately confirm
    // matching to public catalogue entries. Never persist OAuth API titles,
    // channel details, playlist names, artwork or private video IDs.
    let video = (|| {
        let snippet = &v["snippet"];
        if matches!(
            snippet["title"].as_str()?,
            "" | "Deleted video" | "Private video"
        ) {
            return None;
        }
        let id = if liked {
            &v["id"]
        } else {
            &snippet["resourceId"]["videoId"]
        }
        .as_str()?;
        catalog::valid_id(id).then(|| id.to_owned())
    })();
    Row { track: None, video }
}
fn choice(p: Provider, r: &Value) -> Option<Choice> {
    let id = r["id"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })?
        .to_owned();
    let name = clean(r["snippet"]["title"].as_str()?, 48);
    let count = r["contentDetails"]["itemCount"].as_u64();
    let selection = Selection::Playlist(id);
    Some(Choice {
        provider: p,
        name,
        selection,
        count,
    })
}
fn client() -> Outcome<&'static Client> {
    static CLIENT: std::sync::OnceLock<Option<Client>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .pool_max_idle_per_host(1)
                .pool_idle_timeout(Duration::from_secs(20))
                .build()
                .ok()
        })
        .as_ref()
        .ok_or("Network unavailable.")
}
pub(super) fn load(
    p: Provider,
    selection: Option<Selection>,
    stop: &AtomicBool,
) -> Outcome<Loaded> {
    let client = client()?;
    let likes = matches!(selection, Some(Selection::Likes));
    let browse = selection.is_none();

    let mut token = p.grant(client, stop)?;
    // Retry a rejected read once per import, using the newest rotated refresh
    // token. Never replay authorization codes, permission denials or quotas.
    let mut retried = false;
    let mut read = |req: RequestBuilder| -> Outcome<Value> {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let first = req.try_clone().ok_or("Cannot prepare library request.")?;
        match request(first.bearer_auth(&token)) {
            Err(UNAUTHORIZED) if !retried && !stop.load(Ordering::Relaxed) => {
                retried = true;
                token = p.grant(client, stop)?;
                request(req.bearer_auth(&token))
            }
            result => result,
        }
    };
    let get = |url: &str| client.get(url);
    let mut name = String::new();
    let base=match (p,selection){
        (YouTube,None)=>"https://www.googleapis.com/youtube/v3/playlists?part=snippet,contentDetails&mine=true&fields=nextPageToken,items(id,snippet/title,contentDetails/itemCount)".to_owned(),
        (YouTube,Some(Selection::Playlist(id)))=>{
name="My playlist".to_owned();
            format!("https://www.googleapis.com/youtube/v3/playlistItems?part=snippet&playlistId={id}&fields=nextPageToken,items(snippet(title,resourceId/videoId))")
        }
        (YouTube,Some(Selection::Likes))=>{
            name="Liked videos".into();
            "https://www.googleapis.com/youtube/v3/videos?part=snippet&myRating=like&fields=nextPageToken,items(id,snippet/title)".to_owned()
        }
    };
    let mut choices = Vec::new();
    if browse {
        choices.push(Choice {
            provider: p,
            name: "Liked videos".into(),
            selection: Selection::Likes,
            count: None,
        });
    }
    let mut tracks = Vec::new();
    let mut page_token = String::new();
    let max_pages = if browse { 20 } else { 200 };
    for page in 0..max_pages {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let req = match p {
            YouTube => {
                let req = get(&base).query(&[("maxResults", 50)]);
                if page_token.is_empty() {
                    req
                } else {
                    req.query(&[("pageToken", &page_token)])
                }
            }
        };
        let v = read(req)?;
        let rows = v["items"]
            .as_array()
            .filter(|r| r.len() <= 50)
            .ok_or("Provider returned an invalid page.")?;
        for r in rows {
            if browse {
                choices.extend(choice(p, r));
            } else {
                tracks.push(youtube_row(r, likes))
            }
        }
        let next = v["nextPageToken"].as_str().unwrap_or_default();
        let done = match p {
            YouTube => next.is_empty(),
        };
        if done || (browse && page + 1 == max_pages) {
            return if browse {
                Ok(Loaded::Choices(choices))
            } else if tracks.is_empty() {
                Err("This list is empty.")
            } else {
                Ok(Loaded::Lists(vec![Source {
                    name,
                    items: tracks,
                }]))
            };
        }
        if next == page_token {
            return Err("Provider pagination stalled. Try again later.");
        }
        page_token = next.to_owned();
    }
    Err("This list exceeds 10,000 entries. Choose a smaller list.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playlist_input_and_callback() {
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
    fn rejects_ambiguous_or_incomplete_grants() {
        for query in [
            "state=a&code=1&code=2",
            "state=a&error=x&code=2",
            "state=a&code=x#fragment",
            "code=1",
        ] {
            assert!(callback(&format!("GET /?{query} HTTP/1.1"), "a", "/").is_none());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        assert!(wait(listener, "a", "/", &AtomicBool::new(true)).is_err());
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
            write!(socket, "GET {path} HTTP/1.1\r\n").unwrap();
            std::thread::sleep(Duration::from_millis(130));
            write!(socket, "Host: {addr}\r\n\r\n").unwrap();
            let mut answer = String::new();
            socket.read_to_string(&mut answer).unwrap();
            assert!(answer.contains("no-store"));
            assert_eq!(
                answer.contains("Authorization received"),
                path.ends_with("code=ok")
            );
        }
        assert_eq!(worker.join().unwrap(), Ok("ok".into()));
    }
    #[test]
    fn provider_data_boundaries() {
        let liked = serde_json::json!({"id":"AAAAAAAAAAA","snippet":{"title":"Original"}});
        assert_eq!(
            youtube_row(&liked, true).video.as_deref(),
            Some("AAAAAAAAAAA")
        );
        assert!(youtube_row(&liked, false).video.is_none());
    }
    #[test]
    fn metadata_only() {
        assert!(youtube_row(&serde_json::json!({"snippet":{"resourceId":{"videoId":"AAAAAAAAAAA"},"title":"Private video"}}),false).video.is_none());
    }
}
