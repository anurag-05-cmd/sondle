// Personal Cloudflare D1 adapter. No Workers deployment or billing endpoints.
use super::super::super::imports::{random, wait};
use super::{Duration, Result, Value, accounts, json};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::blocking::{Client, RequestBuilder};
use sha2::{Digest, Sha256};
use std::{io::Read, net::TcpListener, sync::atomic::AtomicBool};
// Private PKCE client. Users outside the registering account cannot consent yet.
const CLIENT: Option<&str> = match option_env!("SONDLE_CLOUDFLARE_CLIENT_ID") {
    Some(v) if !v.is_empty() => Some(v),
    _ => Some("06edd3ecd1cbc964469b8a1d74bf78df"),
};
const SCOPES: &str = "account-settings.read d1.write offline_access";
fn valid_grant(grant: &str) -> bool {
    let required = ["account-settings.read", "d1.write"];
    required
        .iter()
        .all(|key| grant.split_ascii_whitespace().any(|v| v == *key))
        && grant
            .split_ascii_whitespace()
            .all(|v| SCOPES.split_ascii_whitespace().any(|scope| v == scope))
}
const REDIRECT: &str = "http://127.0.0.1:45831/callback";
const API: &str = "https://api.cloudflare.com/client/v4/accounts";
const NAME: &str = "sondle-personal-v1";
const VAULT: &str = "SondleAudioV2/Personal/D1/v1";
pub(super) fn configured() -> bool {
    CLIENT.is_some_and(|s| !s.is_empty())
}
pub(super) fn disconnect() {
    accounts::forget(VAULT)
}
fn fetch(req: RequestBuilder) -> Result<Value> {
    let response = req
        .send()
        .map_err(|_| "Cloudflare unreachable. Changes stay on this PC.")?;
    match response.status().as_u16() {
        200..=299 => {}
        400 | 401 | 403 => return Err("Cloudflare denied access. Check consent or reconnect."),
        429 => return Err("Cloudflare request limit. Try later."),
        _ => return Err("Cloudflare request failed. Check Workers Free limits."),
    }
    let mut bytes = Vec::new();
    response
        .take(4_194_305)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cloudflare response interrupted.")?;
    if bytes.len() > 4_194_304 {
        return Err("Cloudflare response exceeds the safe limit.");
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Cloudflare response.")
}
fn body(req: RequestBuilder, v: &Value) -> RequestBuilder {
    req.header("Content-Type", "application/json")
        .body(v.to_string())
}
fn id(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| {
            (32..=36).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        })
        .ok_or("Invalid Cloudflare resource ID.")
}
pub(super) struct Database {
    http: Client,
    token: String,
    url: String,
    pub binding: Value,
}
impl Database {
    pub fn open(binding: &Value, connect: bool) -> Result<Self> {
        let client = CLIENT
            .filter(|_| configured())
            .ok_or("Cloudflare sign-in is not configured in this build.")?;
        let http = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| "No network")?;
        let mut fields = vec![("client_id", client.to_owned())];
        let old = accounts::read(VAULT).and_then(|b| String::from_utf8(b).ok());
        if connect {
            let listener = TcpListener::bind(("127.0.0.1", 45831))
                .map_err(|_| "Sign-in port busy. Close other sign-in windows.")?;
            let state = random()?;
            let secret = random()?;
            let challenge = B64.encode(Sha256::digest(secret.as_bytes()));
            let mut url = reqwest::Url::parse("https://dash.cloudflare.com/oauth2/auth")
                .map_err(|_| "Invalid OAuth URL")?;
            url.query_pairs_mut().extend_pairs([
                ("client_id", client),
                ("redirect_uri", REDIRECT),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("state", &state),
                ("code_challenge_method", "S256"),
                ("code_challenge", &challenge),
            ]);
            if !accounts::browser(url.as_str()) {
                return Err("Could not open browser.");
            }
            let code = wait(listener, &state, "/callback", &AtomicBool::new(false))?;
            fields.extend([
                ("grant_type", "authorization_code".into()),
                ("redirect_uri", REDIRECT.into()),
                ("code", code),
                ("code_verifier", secret),
            ]);
        } else {
            fields.extend([
                ("grant_type", "refresh_token".into()),
                ("refresh_token", old.clone().ok_or("Reconnect Cloudflare.")?),
            ]);
        }
        let response = fetch(
            http.post("https://dash.cloudflare.com/oauth2/token")
                .form(&fields),
        )?;
        if response["scope"].as_str().is_some_and(|v| !valid_grant(v)) {
            return Err("Unexpected Cloudflare permissions. Revoke access and reconnect.");
        }
        let token = response["access_token"]
            .as_str()
            .filter(|v| !v.trim().is_empty() && v.len() <= 8192)
            .ok_or("Reconnect Cloudflare.")?
            .to_owned();
        let refresh = response["refresh_token"]
            .as_str()
            .or(if connect { None } else { old.as_deref() })
            .ok_or("Cloudflare did not grant offline access.")?;
        if !connect && !accounts::store(VAULT, refresh.as_bytes()) {
            return Err("Could not store Cloudflare session securely.");
        }
        let binding = if connect {
            let memberships = fetch(http.get(API).query(&[("per_page", 2)]).bearer_auth(&token))?;
            let rows = memberships["result"]
                .as_array()
                .ok_or("Cloudflare accounts unavailable.")?;
            if rows.len() != 1
                || memberships["result_info"]["total_count"]
                    .as_u64()
                    .is_some_and(|n| n != 1)
            {
                return Err("Authorize only one Workers Free account.");
            }
            let account = id(&rows[0]["id"])?;
            let base = format!("{API}/{account}/d1/database");
            let listing = fetch(http.get(&base).query(&[("name", NAME)]).bearer_auth(&token))?;
            let databases = listing["result"]
                .as_array()
                .ok_or("Unable to list D1 databases.")?;
            let db = if let Some(existing) = databases.iter().find(|v| v["name"] == NAME) {
                id(&existing["uuid"])?.to_owned()
            } else {
                let new = fetch(body(
                    http.post(&base).bearer_auth(&token),
                    &json!({"name":NAME}),
                ))?;
                id(&new["result"]["uuid"])?.to_owned()
            };
            json!({"account":account,"database":db})
        } else {
            binding.clone()
        };
        let url = format!(
            "{API}/{}/d1/database/{}/query",
            id(&binding["account"])?,
            id(&binding["database"])?
        );
        let db = Self {
            http,
            token,
            url,
            binding,
        };
        if connect {
            db.query("CREATE TABLE IF NOT EXISTS sondle_library_v1 (rev INTEGER PRIMARY KEY, data TEXT NOT NULL, saved INTEGER NOT NULL)",json!([]))?;
        }
        if connect && !accounts::store(VAULT, refresh.as_bytes()) {
            return Err("Could not store Cloudflare session securely.");
        }
        Ok(db)
    }
    fn query(&self, sql: &str, params: Value) -> Result<Value> {
        let v = fetch(body(
            self.http.post(&self.url).bearer_auth(&self.token),
            &json!({"sql":sql,"params":params}),
        ))?;
        let result = &v["result"][0];
        if v["success"] != true || result["success"] != true {
            return Err("D1 query failed. Verify backup access.");
        }
        Ok(result["results"].clone())
    }
    pub fn load(&self, previous: bool) -> Result<(u64, String)> {
        let rows = self.query(
            "SELECT rev,data FROM sondle_library_v1 ORDER BY rev DESC LIMIT 1 OFFSET ?",
            json!([if previous { "1" } else { "0" }]),
        )?;
        if rows.as_array().is_some_and(Vec::is_empty) {
            return Ok((0, "{}".to_owned()));
        }
        let n = rows[0]["rev"].as_u64().ok_or("Invalid D1 revision")?;
        Ok((
            n,
            rows[0]["data"]
                .as_str()
                .ok_or("Invalid backup data")?
                .to_owned(),
        ))
    }
    pub fn write(&self, rev: u64, patch: &str, now: u64) -> Result<()> {
        let data=self.query("INSERT INTO sondle_library_v1(rev,data,saved) SELECT CAST(? AS INTEGER)+1,json_patch(COALESCE((SELECT data FROM sondle_library_v1 ORDER BY rev DESC LIMIT 1),'{}'),?),? WHERE COALESCE((SELECT MAX(rev) FROM sondle_library_v1),0)=CAST(? AS INTEGER) RETURNING rev",json!([rev.to_string(),patch,now.to_string(),rev.to_string()]))?;
        if data[0]["rev"].as_u64() != rev.checked_add(1) {
            return Err("Another device saved first. Back up again.");
        }
        self.query(
            "DELETE FROM sondle_library_v1 WHERE rev < (SELECT MAX(rev)-1 FROM sondle_library_v1)",
            json!([]),
        )?;
        Ok(())
    }
    pub fn clear(&self, rev: u64) -> Result<()> {
        let deleted = self.query("DELETE FROM sondle_library_v1 WHERE (SELECT MAX(rev) FROM sondle_library_v1) = CAST(? AS INTEGER) RETURNING rev", json!([rev.to_string()]))?;
        if !deleted
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["rev"] == rev))
        {
            return Err("Backup changed. Review it before deleting.");
        }
        disconnect();
        Ok(())
    }
}

#[test]
fn scopes_are_limited_to_backup() {
    assert!(valid_grant("d1.write offline_access account-settings.read"));
    assert!(!valid_grant("d1.write"));
    assert!(!valid_grant("d1.write account-settings.read workers.write"));
}
