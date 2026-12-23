//! The stored sign-in (`auth.json`) and the access token, refreshed when expired.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::http;
use crate::store;

pub const RELOGIN: &str = "run `~/.fideslayer/merge-hook login`";

/// Same keys as the Python hook wrote, so an existing sign-in still works.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub client_id: String,
    pub token_endpoint: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: f64,
}

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn load(config: &Config) -> Option<Session> {
    let value = store::load_json(&config.auth_path())?;
    serde_json::from_value(value).ok()
}

pub fn save(config: &Config, session: &Session) -> Result<()> {
    store::save_json(&config.auth_path(), &serde_json::to_value(session)?, 0o600)
}

/// Return a usable access token, refreshing it when it expires within a minute.
/// The token is never printed.
pub fn access_token(config: &Config) -> Result<String> {
    let mut session = load(config)
        .filter(|s| !s.access_token.is_empty())
        .ok_or_else(|| anyhow!("signed out, {RELOGIN}"))?;
    if session.expires_at > now() + 60.0 {
        return Ok(session.access_token);
    }
    if session.refresh_token.is_empty() {
        bail!("sign-in expired, {RELOGIN}");
    }
    let reply = http::post_form(
        &session.token_endpoint,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &session.refresh_token),
            ("client_id", &session.client_id),
        ],
    )?;
    let access = reply.body.get("access_token").and_then(|v| v.as_str());
    let access = match (reply.status, access) {
        (200, Some(token)) => token.to_owned(),
        _ => bail!("sign-in expired, {RELOGIN}"),
    };
    if let Some(refresh) = reply.body.get("refresh_token").and_then(|v| v.as_str()) {
        session.refresh_token = refresh.to_owned();
    }
    let lifetime = reply
        .body
        .get("expires_in")
        .and_then(|v| v.as_f64())
        .unwrap_or(3600.0);
    session.access_token = access.clone();
    session.expires_at = now() + lifetime;
    save(config, &session)?;
    Ok(access)
}
