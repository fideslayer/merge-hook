//! The HTTP calls to FidesLayer. Every call has a timeout.

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{Map, Value};

const TIMEOUT: Duration = Duration::from_secs(15);

/// A HTTP answer. A body that is not a JSON object reads as empty.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Map<String, Value>,
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

fn finish(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Reply> {
    let mut response = response.context("cannot reach FidesLayer")?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .context("cannot read FidesLayer's answer")?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    Ok(Reply { status, body })
}

pub fn get(url: &str, bearer: Option<&str>) -> Result<Reply> {
    let mut request = agent().get(url);
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    finish(request.call())
}

pub fn post_json(url: &str, body: &Value) -> Result<Reply> {
    finish(agent().post(url).send_json(body))
}

pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Reply> {
    finish(agent().post(url).send_form(fields.iter().copied()))
}
