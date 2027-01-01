//! Asks the FidesLayer registry whether each System approved the commit.

use anyhow::Result;
use serde_json::Value;
use url::Url;

use super::error::{self, CheckError};
use super::github::PrInfo;
use crate::TokenSource;
use crate::config::Config;
use crate::http;
use crate::store;

/// `Ok(None)` allows the merge. `Ok(Some(message))` blocks it.
/// `has_system` becomes true once the registry lists a System, so a later
/// failure still knows it, also when `tracked.json` cannot be saved.
pub fn check(
    config: &Config,
    tokens: &dyn TokenSource,
    info: &PrInfo,
    has_system: &mut bool,
) -> Result<Option<String>> {
    let bearer = tokens.token().map_err(CheckError::Token)?;
    let systems_url = endpoint(
        &config.registry_url,
        &["github-repositories", &info.repo_id.to_string(), "systems"],
    )?;
    let reply = http::get(systems_url.as_str(), Some(&bearer))?;
    if reply.status == 401 {
        return Err(CheckError::SignInRefused(config.sign_in_hint.to_string()).into());
    }
    let systems = match reply.body.get("systems") {
        Some(Value::Array(list)) if reply.status == 200 => list,
        _ => {
            return Err(CheckError::RegistryStatus(reply.status).into());
        }
    };
    if systems.is_empty() {
        return Ok(None);
    }
    *has_system = true;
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
    Ok(Some(error::not_approved(
        &info.repo,
        &info.number,
        &short,
        &problems.join("\n"),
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
        return Err(CheckError::SignInRefused(config.sign_in_hint.to_string()).into());
    }
    if answer.status >= 500 {
        return Err(CheckError::ValidationStatus(answer.status).into());
    }
    if answer.status == 200 && answer.body.get("status").and_then(Value::as_str) == Some("approved")
    {
        return Ok(None);
    }
    let reason = answer
        .body
        .get("error")
        .or_else(|| answer.body.get("status"))
        .map(text)
        .unwrap_or_else(|| error::http_status(answer.status));
    let name = system
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or(error::UNNAMED_SYSTEM);
    Ok(Some(error::problem_line(name, &reason)))
}

/// A JSON string as it is; any other value as JSON.
fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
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
