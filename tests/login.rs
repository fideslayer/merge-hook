//! OAuth sign-in against a fake authorization server. Maps the Python
//! LoginTests cases. The browser is simulated by calling the loopback callback.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use merge_hook::account::login;
use serde_json::json;
use sha2::{Digest, Sha256};
use support::*;
use url::Url;

/// Fake OAuth server. It checks that the PKCE verifier matches the challenge
/// the browser received.
fn oauth(challenge: Arc<Mutex<String>>) -> (Fake, Arc<Mutex<String>>) {
    let base = Arc::new(Mutex::new(String::new()));
    let base_for_handler = base.clone();
    let handler: Handler = Arc::new(move |req: &Req| {
        let base = base_for_handler.lock().unwrap().clone();
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/.well-known/oauth-authorization-server") => (
                200,
                json!({
                    "authorization_endpoint": format!("{base}/authorize"),
                    "token_endpoint": format!("{base}/token"),
                    "registration_endpoint": format!("{base}/register"),
                }),
            ),
            ("POST", "/register") => (201, json!({ "client_id": "cid" })),
            ("POST", "/token") => {
                let form: HashMap<String, String> =
                    url::form_urlencoded::parse(req.body.as_bytes())
                        .into_owned()
                        .collect();
                if form.get("grant_type").map(String::as_str) == Some("refresh_token") {
                    return (
                        200,
                        json!({ "access_token": "refreshed", "expires_in": 3600 }),
                    );
                }
                let digest = Sha256::digest(
                    form.get("code_verifier")
                        .cloned()
                        .unwrap_or_default()
                        .as_bytes(),
                );
                if URL_SAFE_NO_PAD.encode(digest) != *challenge.lock().unwrap() {
                    return (400, json!({ "error": "invalid_grant" }));
                }
                (
                    200,
                    json!({ "access_token": "at", "refresh_token": "rt", "expires_in": 3600 }),
                )
            }
            _ => (404, json!({ "error": "not_found" })),
        }
    });
    let fake = serve(handler);
    *base.lock().unwrap() = fake.url.clone();
    (fake, base)
}

/// Simulate the browser: read the authorization address, then call back.
fn browser(
    challenge: Arc<Mutex<String>>,
    returned_state: Option<&'static str>,
) -> impl FnMut(&str) {
    move |address: &str| {
        let url = Url::parse(address).unwrap();
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        *challenge.lock().unwrap() = params["code_challenge"].clone();
        assert_eq!(params["code_challenge_method"], "S256");
        let state = returned_state
            .map(str::to_owned)
            .unwrap_or_else(|| params["state"].clone());
        let callback = format!("{}?code=abc&state={}", params["redirect_uri"], state);
        std::thread::spawn(move || {
            let _ = ureq::get(&callback).call();
        });
    }
}

#[test]
fn login_stores_tokens_with_mode_0600() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    login::login(&home.config, &mut browser(challenge, None)).expect("login");

    let saved = merge_hook::store::load_json(&home.config.auth_path()).unwrap();
    assert_eq!(saved["access_token"], "at");
    assert_eq!(saved["refresh_token"], "rt");
    let mode = std::fs::metadata(home.config.auth_path())
        .unwrap()
        .permissions();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn mismatched_state_is_refused() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let err = login::login(&home.config, &mut browser(challenge, Some("forged"))).unwrap_err();
    assert!(err.to_string().contains("state did not match"), "{err}");
    assert!(!home.config.auth_path().exists());
}

#[test]
fn expired_sign_in_is_refreshed_with_the_stored_refresh_token() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge);
    let home = home(&fake.url);
    store_expired(&home.config, &fake.url);
    let token = merge_hook::account::token::access_token(&home.config).unwrap();
    assert_eq!(token, "refreshed");
    let saved = merge_hook::store::load_json(&home.config.auth_path()).unwrap();
    assert_eq!(saved["access_token"], "refreshed");
    assert_eq!(saved["refresh_token"], "rt");
}

fn store_expired(config: &merge_hook::config::Config, base: &str) {
    merge_hook::store::save_json(
        &config.auth_path(),
        &json!({ "client_id": "cid", "token_endpoint": format!("{base}/token"),
                 "access_token": "old", "refresh_token": "rt", "expires_at": 1.0 }),
        0o600,
    )
    .unwrap();
}

#[test]
fn oauth_error_is_reported_before_a_state_mismatch() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let mut open = |address: &str| {
        let url = Url::parse(address).unwrap();
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let callback = format!(
            "{}?error=access_denied&state=forged",
            params["redirect_uri"]
        );
        std::thread::spawn(move || {
            let _ = ureq::get(&callback).call();
        });
    };
    let err = login::login(&home.config, &mut open).unwrap_err();
    assert!(
        err.to_string()
            .contains("sign-in was refused (access_denied)"),
        "{err}"
    );
}
