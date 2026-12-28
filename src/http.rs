//! The HTTP GET to the registry. Every call has a timeout.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Map, Value};
use ureq::tls::{RootCerts, TlsConfig};

use crate::hook::error::CheckError;

const TIMEOUT: Duration = Duration::from_secs(15);

static TRACE_ID: OnceLock<String> = OnceLock::new();

/// RandomState has random keys, and an id of all zeros is not valid.
fn random() -> u64 {
    RandomState::new().build_hasher().finish() | 1
}

/// The trace id of this process: 32 lowercase hex characters.
pub fn trace_id() -> &'static str {
    TRACE_ID.get_or_init(|| format!("{:016x}{:016x}", random(), random()))
}

/// A HTTP answer. A body that is not a JSON object reads as empty.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Map<String, Value>,
}

pub fn get(url: &str, bearer: Option<&str>) -> Result<Reply> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        // The system's certificates: a cloud session's proxy signs with its
        // own authority. SSL_CERT_FILE or SSL_CERT_DIR replaces them.
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut request = agent.get(url).header(
        "traceparent",
        &format!("00-{}-{:016x}-01", trace_id(), random()),
    );
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request.call().map_err(CheckError::RegistryUnreachable)?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(CheckError::RegistryAnswer)?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    Ok(Reply { status, body })
}
