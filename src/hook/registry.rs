//! Asks the FidesLayer registry whether each System approved the commit.

use anyhow::Result;
use serde_json::{Map, Value};
use url::Url;

use super::error::CheckError;
use super::github::PrInfo;
use crate::TokenSource;
use crate::config::Config;
use crate::http;
use crate::store;

/// `Ok(None)` allows the merge. `Ok(Some(message))` blocks it.
pub fn check(config: &Config, tokens: &dyn TokenSource, info: &PrInfo) -> Result<Option<String>> {
    let bearer = tokens.token().map_err(CheckError::Token)?;
    let systems_url = endpoint(
        &config.registry_url,
        &["github-repositories", &info.repo_id.to_string(), "systems"],
    )?;
    let reply = http::get(systems_url.as_str(), Some(&bearer))?;
    if reply.status == 401 {
        return Err(CheckError::SignInRefused {
            hint: config.sign_in_hint.to_string(),
            trace_id: trace_id_of(&reply.body),
        }
        .into());
    }
    let systems = match reply.body.get("systems") {
        Some(Value::Array(list)) if reply.status == 200 => list,
        _ => {
            return Err(CheckError::RegistryStatus {
                status: reply.status,
                trace_id: trace_id_of(&reply.body),
            }
            .into());
        }
    };
    if systems.is_empty() {
        return Ok(None);
    }
    store::remember_tracked(config, &info.repo, info.repo_id)?;

    // One call for each System, all at once: the merge waits for the slowest,
    // not for their sum.
    let answers = std::thread::scope(|scope| {
        let calls: Vec<_> = systems
            .iter()
            .map(|system| scope.spawn(|| validation(config, &bearer, info, system)))
            .collect();
        calls
            .into_iter()
            .map(|call| {
                call.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect::<Result<Vec<_>>>()
    })?;
    let problems: Vec<String> = answers.into_iter().flatten().collect();
    if problems.is_empty() {
        return Ok(None);
    }
    let short: String = info.sha.chars().take(12).collect();
    Ok(Some(format!(
        "FidesLayer merge hook blocked this merge: {}#{} at {short} is not approved.\n{}\nAgent: create and submit a FidesLayer run for this exact commit through the FidesLayer MCP server, then retry the merge.\n",
        info.repo,
        info.number,
        problems.join("\n")
    )))
}

/// `None` when the System approved the commit, else its line of the block.
fn validation(
    config: &Config,
    bearer: &str,
    info: &PrInfo,
    system: &Value,
) -> Result<Option<String>> {
    let sid = match &system["system_id"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(CheckError::NoSystemId.into()),
    };
    let mut url = endpoint(&config.registry_url, &["systems", &sid, "pr-validations"])?;
    url.query_pairs_mut()
        .append_pair("sha", &info.sha)
        .append_pair("repository_id", &info.repo_id.to_string());
    let answer = http::get(url.as_str(), Some(bearer))?;
    if answer.status == 401 {
        return Err(CheckError::SignInRefused {
            hint: config.sign_in_hint.to_string(),
            trace_id: trace_id_of(&answer.body),
        }
        .into());
    }
    if answer.status == 200 && answer.body.get("status").and_then(Value::as_str) == Some("approved")
    {
        return Ok(None);
    }
    let reason = answer
        .body
        .get("error")
        .or_else(|| answer.body.get("status"))
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .unwrap_or_else(|| format!("HTTP {}", answer.status));
    let name = system
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or("unnamed System");
    let trace = trace_id_of(&answer.body).unwrap_or_else(|| http::trace_id().to_owned());
    Ok(Some(format!("- {name}: {reason} (trace code: {trace})")))
}

/// The trace code of a registry answer, when it is not empty.
fn trace_id_of(body: &Map<String, Value>) -> Option<String> {
    body.get("trace_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// `base/api/v1/<segments>`, with each segment percent-encoded.
fn endpoint(base: &str, segments: &[&str]) -> Result<Url> {
    let mut url = Url::parse(base)?;
    url.path_segments_mut()
        .map_err(|()| CheckError::RegistryUrl)?
        .pop_if_empty()
        .extend(["api", "v1"])
        .extend(segments);
    Ok(url)
}
