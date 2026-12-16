// Read-only desktop OAuth. Only the authorization response travels over loopback.
use super::super::accounts;
use super::{Duration, Instant, Loaded, Outcome, Row, Source, Track, catalog, clean};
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

pub(super) enum Selection {
    Playlist(String, String),
    Track(String),
    Likes,
    Albums,
    Album(String, String),
}

pub(super) struct Choice {
    pub name: String,
    pub selection: Selection,
    pub provider: Provider,
    pub count: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SpotifyLink {
    kind: &'static str,
    id: String,
}
impl SpotifyLink {
    pub(super) fn track_id(self) -> Option<String> {
        (self.kind == "track").then_some(self.id)
    }
    pub(super) fn playlist(&self) -> bool {
        self.kind == "playlist"
    }
    pub(super) fn url(&self) -> String {
        format!("https://open.spotify.com/{}/{}", self.kind, self.id)
    }
    pub(super) fn selection(self) -> Selection {
        match self.kind {
            "track" => Selection::Track(self.id),
            "album" => Selection::Album(self.id, String::new()),
            _ => Selection::Playlist(self.id, String::new()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Address {
    Short(Url),
    Direct(SpotifyLink),
}

pub(super) fn address(input: &str) -> Option<Address> {
    let input = input.trim();
    if input.len() > 2048 || input.chars().any(char::is_control) || input.contains('\\') {
        return None;
    }
    let parse = |kind: &str, id: &str| {
        let kind = match kind {
            "album" => "album",
            "track" => "track",
            "playlist" => "playlist",
            _ => return None,
        };
        (id.len() == 22 && id.bytes().all(|c| c.is_ascii_alphanumeric())).then(|| {
            Address::Direct(SpotifyLink {
                kind,
                id: id.to_owned(),
            })
        })
    };
    if let Some(uri) = input.strip_prefix("spotify:") {
        let (kind, id) = uri.split_once(':')?;
        return parse(kind, id);
    }
    let mut u = Url::parse(input).ok()?;
    if u.scheme() != "https"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    u.set_fragment(None);
    let path = u
        .path()
        .trim_end_matches('/')
        .split('/')
        .skip(1)
        .collect::<Vec<_>>();
    match u.host_str()? {
        "open.spotify.com" => match path.as_slice() {
            [kind, id] => parse(kind, id),
            [prefix, kind, id]
                if *prefix == "embed"
                    || prefix.strip_prefix("intl-").is_some_and(|v| {
                        v.len() == 2 && v.bytes().all(|c| c.is_ascii_alphabetic())
                    }) =>
            {
                parse(kind, id)
            }
            _ => None,
        },
        "spotify.link" | "spoti.fi" | "spotify.app.link"
            if path.len() == 1
                && !path[0].is_empty()
                && path[0].len() <= 128
                && path[0]
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)) =>
        {
            Some(Address::Short(u))
        }
        _ => None,
    }
}

// The global client refuses automatic redirects. Validate every redirect before
// sending a new request and never send a bearer token to a link host.
fn expand(
    mut addr: Address,
    mut redirect: impl FnMut(&Url) -> Outcome<String>,
) -> Outcome<SpotifyLink> {
    for hop in 0..=3 {
        match addr {
            Address::Direct(link) => return Ok(link),
            Address::Short(ref url) if hop < 3 => {
                let next = redirect(url)?;
                addr = address(&next).ok_or("Unsupported redirect. Copy the full Spotify link.")?;
            }
            _ => break,
        }
    }
    Err("Too many redirects. Copy the full Spotify link.")
}
mod brainz {
    include!("brainz.rs");
}
pub(super) use brainz::batch;
pub(super) fn preview(addr: Address, stop: &AtomicBool) -> Outcome<Loaded> {
    let http = client()?;
    let link = expand(addr, |url| {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let r = http
            .get(url.clone())
            .timeout(Duration::from_secs(6))
            .send()
            .map_err(|_| "Could not resolve the short link.")?;
        if !r.status().is_redirection() {
            return Err("Copy the full link from Spotify.");
        }
        r.headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .ok_or("Missing Spotify destination.")
    })?;
    if stop.load(Ordering::Relaxed) {
        return Err("Cancelled.");
    }
    if link.playlist() && Spotify.configured() && Spotify.connected() {
        match load(Spotify, Some(link.clone().selection()), stop) {
            Ok(lists) => return Ok(lists),
            Err(_) if !stop.load(Ordering::Relaxed) => {}
            Err(e) => return Err(e),
        }
    }
    if link.kind != "playlist"
        && let Some(list) = brainz::resolve(&link, stop)
    {
        return Ok(Loaded::Lists(vec![list]));
    }
    if stop.load(Ordering::Relaxed) {
        return Err("Cancelled.");
    }
    let title = match request(
        http.get("https://open.spotify.com/oembed")
            .query(&[("url", link.url())]),
    ) {
        Ok(meta) => clean(meta["title"].as_str().unwrap_or("Untitled"), 72),
        Err(_) if link.playlist() => "Imported playlist".into(),
        Err(reason) => format!("Preview unavailable. {reason}"),
    };
    Ok(Loaded::Preview(
        if link.playlist() {
            title
        } else {
            format!("Spotify {}  ·  {title}", link.kind)
        },
        link,
    ))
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
const NOT_OWNED: &str = "Only playlists you own can be transferred from Spotify.";
const EXPIRED: &str = "Authorization has expired. Connect again.";
fn decode_refresh(raw: &str) -> (&str, bool) {
    match raw.strip_prefix("v8-library\n") {
        Some(s) => (s, true),
        None => (raw, false),
    }
}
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
                "Access denied. Check the app’s test users, quota and playlist permissions.",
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
            Spotify => "Sondle/Clients/Spotify",
            YouTube => "Sondle/Clients/GoogleDesktop",
        }
    }
    fn local(self) -> Option<(String, String)> {
        accounts::read(self.app_target()).and_then(|v| serde_json::from_slice(&v).ok())
    }
    pub(super) fn configured(self) -> bool {
        !self.client().is_empty()
    }
    fn client(self) -> String {
        if let Some((id, _)) = self.local() {
            return id;
        }
        match self {
            Spotify => option_env!("SONDLE_SPOTIFY_CLIENT_ID"),
            // Public Desktop client ID only. Google Auth is in restricted testing.
            YouTube => option_env!("SONDLE_GOOGLE_CLIENT_ID")
                .filter(|v| !v.trim().is_empty())
                .or(Some(
                    "542928874401-kf2d8qki3vgblmn6kb8v3033itst2510.apps.googleusercontent.com",
                )),
        }
        .unwrap_or_default()
        .trim()
        .to_owned()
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
    fn grant(self, client: &Client, stop: &AtomicBool, library: bool) -> Outcome<String> {
        let vault = self.vault();
        let saved = accounts::read(&vault).and_then(|b| String::from_utf8(b).ok());
        let (refresh, has_library) = saved
            .as_deref()
            .map(|s| {
                let (value, library) = decode_refresh(s);
                (Some(value), library)
            })
            .unwrap_or((None, false));
        let needs_upgrade = self == Spotify && library && !has_library;
        let refresh = if needs_upgrade { None } else { refresh };
        let auth = self.exchange(client, stop, refresh, library || has_library);
        if auth == Err(EXPIRED) && refresh.is_some() && !stop.load(Ordering::Relaxed) {
            accounts::forget(&vault);
            return self.exchange(client, stop, None, library);
        }
        auth
    }
    fn exchange(
        self,
        client: &Client,
        stop: &AtomicBool,
        refresh: Option<&str>,
        library: bool,
    ) -> Outcome<String> {
        let id = self.client();
        if id.is_empty() {
            return Err("Account connection is unavailable in this build.");
        }
        let (auth, token, scope, path) = match self {
            Spotify => (
                "https://accounts.spotify.com/authorize",
                "https://accounts.spotify.com/api/token",
                if library {
                    "playlist-read-private user-library-read"
                } else {
                    "playlist-read-private"
                },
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
        let mut body = vec![("client_id", id.clone())];
        if self == YouTube
            && let Some((_, secret)) = self.local()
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
            let port = if self == Spotify { 8000 } else { 0 };
            let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|_| {
                if self == Spotify {
                    "Spotify callback port 8000 is busy. Close the other sign-in and retry."
                } else {
                    "Cannot open local sign-in listener."
                }
            })?;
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
                url.query_pairs_mut().extend_pairs([
                    ("access_type", "offline"),
                    ("prompt", "select_account consent"),
                ]);
            }
            if self == Spotify {
                url.query_pairs_mut().append_pair("show_dialog", "true");
            }
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled.");
            }
            if !accounts::browser(url.as_str()) {
                return Err("Set a default browser to sign in.");
            }
            let code = wait(listener, &state, path, stop).map_err(|reason| {
                if self == YouTube && matches!(reason, "Permission declined." | "Sign-in cancelled or timed out. Try again.") {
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
            let stored = if self == Spotify && library {
                format!("v8-library\n{next}")
            } else {
                next.to_owned()
            };
            if !accounts::store(&vault, stored.as_bytes()) {
                return Err("Unable to save connection in Windows Credential Manager.");
            }
        } else if refresh.is_none() {
            return Err("No offline access granted. Reconnect the app.");
        }
        Ok(access.to_owned())
    }
}
fn spotify_row(v: &Value) -> Row {
    let t = v.get("item").or_else(|| v.get("track")).unwrap_or(v);
    let track = (|| {
        if t["restrictions"]["reason"].is_string()
            || t["type"] != "track"
            || t["is_local"] == true
            || t["is_playable"] == false
        {
            return None;
        }
        Some(Track {
            track_name: clean(t["name"].as_str()?, 160),
            artist_name: clean(t["artists"][0]["name"].as_str()?, 160),
            album_name: t["album"]["name"].as_str().map(|s| clean(s, 160)),
            duration_ms: t["duration_ms"].as_u64(),
        })
    })();
    Row { track, video: None }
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
fn owned(row: &Value, user: &str) -> bool {
    !user.is_empty() && row["owner"]["id"].as_str() == Some(user)
}
fn choice(p: Provider, r: &Value, owner: &str, albums: bool) -> Option<Choice> {
    if p == Spotify && !albums && !owned(r, owner) {
        return None;
    }
    let r = if albums { &r["album"] } else { r };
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
    let name = clean(
        if p == Spotify {
            r["name"].as_str()?
        } else {
            r["snippet"]["title"].as_str()?
        },
        48,
    );
    let count = r["items"]["total"]
        .as_u64()
        .or_else(|| r["tracks"]["total"].as_u64())
        .or_else(|| r["total_tracks"].as_u64())
        .or_else(|| r["contentDetails"]["itemCount"].as_u64());
    let selection = if albums {
        Selection::Album(id, name.clone())
    } else {
        Selection::Playlist(id, name.clone())
    };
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
    let albums = matches!(selection, Some(Selection::Albums));
    let browse = selection.is_none() || albums;
    let library = p == Spotify
        && (likes
            || albums
            || matches!(selection, Some(Selection::Album(..) | Selection::Track(_))));
    let mut token = p.grant(client, stop, library)?;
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
                token = p.grant(client, stop, library)?;
                request(req.bearer_auth(&token))
            }
            result => result,
        }
    };
    let get = |url: &str| client.get(url);
    let mut owner = String::new();
    // Reading a shared playlist is insufficient permission to transfer it.
    if p == Spotify && !library {
        let user = read(get("https://api.spotify.com/v1/me"))?;
        owner = user["id"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or("Cannot verify playlist ownership.")?
            .to_owned();
    }
    let mut name = String::new();
    if let Some(Selection::Track(id) | Selection::Album(id, _)) = &selection
        && p == Spotify
    {
        let kind = if matches!(selection, Some(Selection::Track(_))) {
            "track"
        } else {
            "album"
        };
        let membership = read(
            get("https://api.spotify.com/v1/me/library/contains")
                .query(&[("uris", format!("spotify:{kind}:{id}"))]),
        )?;
        if membership[0] != true {
            return Err("Only music saved in your Spotify library can be transferred.");
        }
    }
    let base=match (p,selection){
        (Spotify,Some(Selection::Track(id)))=>{
            let row=spotify_row(&read(get(&format!("https://api.spotify.com/v1/tracks/{id}")))?);
            let track=row.track.as_ref().ok_or("This recording is unavailable.")?;
            return Ok(Loaded::Lists(vec![Source{name:clean(&track.track_name,48),items:vec![row]}]))
        }
        (Spotify,None)=>"https://api.spotify.com/v1/me/playlists".to_owned(),
        (YouTube,None)=>"https://www.googleapis.com/youtube/v3/playlists?part=snippet,contentDetails&mine=true&fields=nextPageToken,items(id,snippet/title,contentDetails/itemCount)".to_owned(),
        (Spotify,Some(Selection::Playlist(id,label)))=>{
            let addr=format!("https://api.spotify.com/v1/playlists/{id}");
            let meta=read(get(&addr).query(&[("fields","name,owner(id)")]))?;
            if !owned(&meta,&owner){return Err(NOT_OWNED)}
            name=clean(meta["name"].as_str().unwrap_or(&label),48);
            format!("{addr}/items")
        }
        (YouTube,Some(Selection::Playlist(id,_)))=>{
            name="My playlist".to_owned();
            format!("https://www.googleapis.com/youtube/v3/playlistItems?part=snippet&playlistId={id}&fields=nextPageToken,items(snippet(title,resourceId/videoId))")
        }
        (Spotify,Some(Selection::Likes))=>{
            name="Liked songs".into();
            "https://api.spotify.com/v1/me/tracks".to_owned()
        }
        (YouTube,Some(Selection::Likes))=>{
            name="Liked videos".into();
            "https://www.googleapis.com/youtube/v3/videos?part=snippet&myRating=like&fields=nextPageToken,items(id,snippet/title)".to_owned()
        }
        (Spotify,Some(Selection::Albums))=>"https://api.spotify.com/v1/me/albums".to_owned(),
        (Spotify,Some(Selection::Album(id,label)))=>{
            name=if label.is_empty(){
                let meta=read(get(&format!("https://api.spotify.com/v1/albums/{id}")))?;
                clean(meta["name"].as_str().unwrap_or("Saved album"),48)
            }else{label};
            format!("https://api.spotify.com/v1/albums/{id}/tracks")
        }
        _=>return Err("This account does not support albums."),
    };
    let mut choices = Vec::new();
    if browse && !albums {
        choices.push(Choice {
            provider: p,
            name: if p == Spotify {
                "Liked songs"
            } else {
                "Liked videos"
            }
            .into(),
            selection: Selection::Likes,
            count: None,
        });
        if p == Spotify {
            choices.push(Choice {
                provider: p,
                name: "Browse saved albums".into(),
                selection: Selection::Albums,
                count: None,
            });
        }
    }
    let mut tracks = Vec::new();
    let mut offset = 0;
    let mut page_token = String::new();
    let max_pages = if browse { 20 } else { 200 };
    let mut expected = None;
    for page in 0..max_pages {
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
        let v = read(req)?;
        if !browse && p == Spotify {
            let total = v["total"]
                .as_u64()
                .ok_or("Missing playlist total. Try again later.")?;
            if expected.is_some_and(|prior| prior != total)
                || v["offset"].as_u64() != Some(offset as u64)
            {
                return Err("Playlist changed or a page is missing. Please retry.");
            }
            expected = Some(total);
        }
        let rows = v["items"]
            .as_array()
            .filter(|r| r.len() <= 50)
            .ok_or("Provider returned an invalid page.")?;
        for r in rows {
            if browse {
                choices.extend(choice(p, r, &owner, albums));
            } else if p == Spotify {
                let mut row = spotify_row(r);
                if base.contains("/albums/")
                    && let Some(t) = &mut row.track
                {
                    t.album_name = Some(name.clone());
                }
                tracks.push(row);
            } else {
                tracks.push(youtube_row(r, likes))
            }
        }
        offset += rows.len();
        let next = v["nextPageToken"].as_str().unwrap_or_default();
        let done = match p {
            Spotify => v["next"].is_null(),
            YouTube => next.is_empty(),
        };
        if done || (browse && page + 1 == max_pages) {
            return if browse {
                if choices.is_empty() {
                    Err("No accessible albums found.")
                } else {
                    Ok(Loaded::Choices(choices))
                }
            } else if expected.is_some_and(|n| n != tracks.len() as u64) {
                Err("Incomplete provider response. No tracks imported.")
            } else if tracks.is_empty() {
                Err("This list is empty.")
            } else {
                Ok(Loaded::Lists(vec![Source {
                    name,
                    items: tracks,
                }]))
            };
        }
        if (p == Spotify && rows.is_empty()) || (p == YouTube && next == page_token) {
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
        let id = "0123456789abcdefghijAB";
        for kind in ["playlist", "album", "track"] {
            for input in [
                format!("spotify:{kind}:{id}"),
                format!("https://open.spotify.com/intl-in/{kind}/{id}?si=x"),
                format!("https://open.spotify.com/{kind}/{id}/"),
            ] {
                let parsed = expand(address(&input).unwrap(), |_| panic!()).unwrap();
                assert_eq!(
                    parsed.url(),
                    format!("https://open.spotify.com/{kind}/{id}")
                );
            }
        }
        for bad in [
            "https://open.spotify.com.example.org/playlist/",
            "https://user@open.spotify.com/track/",
            "http://open.spotify.com/album/",
            "spotify:episode:",
            "https://open.spotify.com:8000/album/",
        ] {
            assert!(address(&format!("{bad}{id}")).is_none());
        }
        let short = address("https://spotify.link/abc").unwrap();
        assert!(expand(short, |_| Ok("https://example.org".into())).is_err());
        assert!(
            expand(address("https://spoti.fi/xyz").unwrap(), |_| Ok(
                "https://spoti.fi/xyz".into()
            ))
            .is_err()
        );
        assert_eq!(
            expand(address("https://spotify.link/abc").unwrap(), |_| Ok(
                format!("https://open.spotify.com/album/{id}")
            ))
            .unwrap()
            .kind,
            "album"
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
        let row = serde_json::json!({"id":"ABC","name":"Owned","owner":{"id":"listener"}});
        assert!(choice(Spotify, &row, "outsider", false).is_none());
        assert!(choice(Spotify, &row, "listener", false).is_some());
        assert!(
            choice(
                Spotify,
                &serde_json::json!({"album":{"id":"ABC","name":"Record"}}),
                "",
                true
            )
            .is_some()
        );
        let liked = serde_json::json!({"id":"AAAAAAAAAAA","snippet":{"title":"Original"}});
        assert_eq!(
            youtube_row(&liked, true).video.as_deref(),
            Some("AAAAAAAAAAA")
        );
        assert!(youtube_row(&liked, false).video.is_none());
        assert_eq!(decode_refresh("legacy"), ("legacy", false));
        assert_eq!(decode_refresh("v8-library\nexample"), ("example", true));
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
        assert!(youtube_row(&serde_json::json!({"snippet":{"resourceId":{"videoId":"AAAAAAAAAAA"},"title":"Private video"}}),false).video.is_none());
    }
}
