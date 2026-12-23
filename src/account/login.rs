//! OAuth sign-in with a loopback callback, PKCE (S256) and a checked state.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::account::token::{self, Session};
use crate::config::Config;
use crate::http;

const CALLBACK_WAIT: Duration = Duration::from_secs(300);

/// Run the sign-in. `open` receives the authorization address; the caller
/// shows it and opens the browser.
pub fn login(config: &Config, open: &mut dyn FnMut(&str)) -> Result<()> {
    let meta = http::get(
        &format!("{}/.well-known/oauth-authorization-server", config.mcp_url),
        None,
    )?;
    if meta.status != 200 {
        bail!("sign-in metadata returned HTTP {}", meta.status);
    }
    let endpoint = |key: &str| -> Result<String> {
        meta.body
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("sign-in metadata has no {key}"))
    };
    let authorize = endpoint("authorization_endpoint")?;
    let token_endpoint = endpoint("token_endpoint")?;
    let register = endpoint("registration_endpoint")?;

    let listener = TcpListener::bind("127.0.0.1:0").context("cannot open the callback port")?;
    let redirect = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr()?.port()
    );
    let registration = http::post_json(
        &register,
        &json!({
            "client_name": "FidesLayer merge hook",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }),
    )?;
    let client_id = match registration.body.get("client_id").and_then(Value::as_str) {
        Some(id) if matches!(registration.status, 200 | 201) => id.to_owned(),
        _ => bail!("client registration returned HTTP {}", registration.status),
    };

    let verifier = random_token(64)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_token(24)?;
    let mut url = Url::parse(&authorize).context("bad authorization endpoint")?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);
    open(url.as_str());

    let params = wait_for_callback(&listener, CALLBACK_WAIT)?;
    if let Some(error) = params.get("error") {
        bail!("sign-in was refused ({error})");
    }
    if params.get("state") != Some(&state) {
        bail!("sign-in state did not match, run login again");
    }
    let code = params
        .get("code")
        .ok_or_else(|| anyhow!("sign-in timed out"))?;

    let exchange = http::post_form(
        &token_endpoint,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
        ],
    )?;
    let access = exchange.body.get("access_token").and_then(Value::as_str);
    match (exchange.status, access) {
        (200, Some(access)) => {
            let session = Session {
                client_id,
                token_endpoint,
                access_token: access.to_owned(),
                refresh_token: exchange
                    .body
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                expires_at: token::now()
                    + exchange
                        .body
                        .get("expires_in")
                        .and_then(Value::as_f64)
                        .unwrap_or(3600.0),
            };
            token::save(config, &session)
        }
        _ => bail!("token exchange returned HTTP {}", exchange.status),
    }
}

fn random_token(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| anyhow!("cannot read random bytes: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Wait for one `/callback` request. Other requests get a 404 and the wait goes on.
fn wait_for_callback(listener: &TcpListener, wait: Duration) -> Result<HashMap<String, String>> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(params) = answer(stream)? {
                    return Ok(params);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    bail!("sign-in timed out");
                }
                sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn answer(mut stream: TcpStream) -> Result<Option<HashMap<String, String>>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    if BufReader::new(&stream).read_line(&mut line).is_err() {
        return Ok(None);
    }
    let target = line.split_whitespace().nth(1).unwrap_or("/");
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok();
    match url.filter(|u| u.path() == "/callback") {
        Some(url) => {
            respond(
                &mut stream,
                200,
                "FidesLayer sign-in is complete. You can close this tab.\n",
            )?;
            Ok(Some(url.query_pairs().into_owned().collect()))
        }
        None => {
            respond(&mut stream, 404, "not found\n")?;
            Ok(None)
        }
    }
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) -> Result<()> {
    let reason = if status == 200 { "OK" } else { "Not Found" };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}
