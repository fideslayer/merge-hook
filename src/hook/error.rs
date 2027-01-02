//! Why a merge could not be checked. Each message says the cause and, where
//! there is one, the next step.

use std::fmt;
use std::path::PathBuf;

use crate::TokenError;

/// The next step when the pull request cannot be told from the call.
const NAME_IT: &str = "Merge with the pull request number and -R owner/repo";

/// The block or warning text of a sign-in the registry refused.
const REFUSED_SIGN_IN: &str = "sign-in was refused";

#[derive(Debug)]
pub enum CheckError {
    GhNoDirectory(String),
    GhNotInstalled,
    GhSpawn(String),
    GhTimedOut(String),
    GhNotSignedIn,
    /// What `gh` wrote to its error output.
    GhStderr(String),
    /// `gh` exited with this code and no error output.
    GhExit(i32),
    /// `gh` failed with no code and no error output.
    GhSilent,
    /// `git` failed; `stderr` is its own words.
    GitFailed {
        command: String,
        status: std::process::ExitStatus,
        stderr: String,
    },
    NoDirectory,
    NoHeadCommit,
    NoPrUrl,
    UnexpectedPrUrl,
    NoRepositoryName,
    GitSpawn(std::io::Error),
    GitTimedOut,
    NoRepositoryId,
    NoSystemId,
    /// The pull request a GraphQL merge targets cannot be told.
    UnknownGraphqlTarget,
    /// The pull request an MCP merge targets cannot be told.
    UnknownMcpTarget,
    /// The directory a merge runs in cannot be told.
    UnknownDirectory,
    /// `GH_REPO` names the repository of a `gh api` placeholder.
    UnknownRepository,
    /// `gh api` failed for this path.
    Read(String, anyhow::Error),
    /// The answer of this command is not JSON.
    BadJson(String, serde_json::Error),
    RegistryUnreachable(ureq::Error),
    RegistryAnswer(ureq::Error),
    /// The token source gave no token. Its error is the cause.
    Token(TokenError),
    SignInRefused(String),
    /// The HTTP status of the systems lookup.
    RegistryStatus(u16),
    /// The HTTP status of the pr-validations lookup of one System.
    ValidationStatus(u16),
    RegistryUrl,
    /// The pull request lookup gave something that is not a list.
    NotAList(String),
    /// This session has no GraphQL API, so `gh pr view` does not work.
    GraphqlRefused,
    /// The pull request URL is not one of github.com.
    BadUrl(String),
    /// `-R` names a host other than github.com.
    OtherHost(String),
    /// The pull request of the current branch cannot be told.
    NoBranch(Box<CheckError>),
    /// The remotes of the directory cannot be listed.
    Remotes(Box<CheckError>),
    BadRemoteUrl(url::ParseError),
    NotGithubUrl,
    NotGithubHost(String),
    NoOwnerName,
    /// An SSH host alias cannot be resolved.
    SshResolve(String, Box<CheckError>),
    NotHostName,
    SshSpawn(std::io::Error),
    SshTimedOut,
    SshFailed(std::process::ExitStatus),
    NoSshHostname,
    NoOpenPr(String),
    ManyOpenPrs(String),
    /// The list of tracked repositories cannot be read.
    TrackedRead(PathBuf, std::io::Error),
    /// The list of tracked repositories cannot be parsed.
    TrackedParse(PathBuf, serde_json::Error),
    /// The list of tracked repositories cannot be saved.
    TrackedSave(PathBuf, SaveCause),
}

/// Why a file could not be saved. `Display` is the raw detail, for the cause chain.
#[derive(Debug)]
pub enum SaveCause {
    /// The path has no folder or no name.
    BadPath(&'static str),
    Io(std::io::Error),
    Clock(std::time::SystemTimeError),
    Json(serde_json::Error),
}

impl SaveCause {
    /// The cause in plain words, for the main message.
    fn plain(&self) -> &'static str {
        match self {
            Self::Io(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                "no write access"
            }
            Self::Io(_) => "the folder cannot be written",
            Self::BadPath(_) => "the path is not a file path",
            Self::Clock(_) | Self::Json(_) => "the content cannot be prepared",
        }
    }
}

impl fmt::Display for SaveCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadPath(what) => write!(f, "{what}"),
            Self::Io(err) => write!(f, "{err}"),
            Self::Clock(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SaveCause {}

impl From<std::io::Error> for SaveCause {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<std::time::SystemTimeError> for SaveCause {
    fn from(err: std::time::SystemTimeError) -> Self {
        Self::Clock(err)
    }
}

impl From<serde_json::Error> for SaveCause {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GhNoDirectory(dir) => {
                write!(f, "cannot run gh: the directory {dir} does not exist.")
            }
            Self::GhNotInstalled => write!(
                f,
                "gh is not installed. Install the GitHub CLI (gh), then run `gh auth login`."
            ),
            Self::GhSpawn(cause) => write!(f, "cannot run gh: {cause}"),
            Self::GhTimedOut(command) => write!(f, "gh {command} timed out"),
            Self::GhNotSignedIn => write!(f, "gh is not signed in. Run `gh auth login`."),
            Self::GhStderr(text) => write!(f, "{text}"),
            Self::GhExit(code) => write!(f, "gh failed with exit code {code}."),
            Self::GhSilent => write!(
                f,
                "gh failed with no exit code and no error output. Run the same gh command to see its error."
            ),
            Self::GitFailed {
                command,
                status,
                stderr,
            } => write!(f, "git {command} failed, {status}. Git's error: {stderr}"),
            Self::NoDirectory => write!(f, "no directory to run git in"),
            Self::NoHeadCommit => write!(f, "the pull request has no head commit"),
            Self::NoPrUrl => write!(f, "the pull request has no URL"),
            Self::UnexpectedPrUrl => write!(f, "unexpected pull request URL"),
            Self::GitSpawn(cause) => write!(f, "cannot run git: {cause}"),
            Self::GitTimedOut => write!(f, "git timed out"),
            Self::NoRepositoryName => write!(f, "the repository has no full name"),
            Self::NoRepositoryId => write!(f, "repository has no numeric id"),
            Self::NoSystemId => write!(f, "a System in the registry has no id"),
            Self::UnknownGraphqlTarget => {
                write!(
                    f,
                    "cannot tell which pull request the GraphQL merge targets"
                )
            }
            Self::UnknownMcpTarget => {
                write!(f, "cannot tell which pull request the MCP merge targets")
            }
            Self::UnknownRepository => write!(
                f,
                "cannot tell which repository GH_REPO names. Merge with the pull request number and -R owner/repo"
            ),
            Self::UnknownDirectory => write!(f, "cannot tell which directory the merge runs in"),
            Self::Read(path, _) => write!(f, "cannot read {path}"),
            Self::BadJson(command, _) => write!(f, "{command} gave bad JSON"),
            Self::RegistryUnreachable(_) => write!(f, "cannot reach FidesLayer"),
            Self::RegistryAnswer(_) => write!(f, "cannot read FidesLayer's answer"),
            Self::Token(_) => write!(f, "cannot get a FidesLayer token"),
            Self::SignInRefused(hint) => write!(f, "{REFUSED_SIGN_IN}, {hint}"),
            Self::RegistryStatus(status) if *status >= 500 => write!(
                f,
                "FidesLayer failed: its systems lookup returned HTTP {status}"
            ),
            Self::RegistryStatus(429) => write!(
                f,
                "FidesLayer is rate limited: its systems lookup returned HTTP 429"
            ),
            Self::ValidationStatus(status) => write!(
                f,
                "FidesLayer failed: its validation lookup returned HTTP {status}"
            ),
            Self::RegistryStatus(200) => write!(
                f,
                "the systems lookup returned HTTP 200 with no list of Systems. Check the registry URL"
            ),
            Self::RegistryStatus(status) => write!(
                f,
                "the systems lookup returned HTTP {status}. Check your FidesLayer access and the registry URL"
            ),
            Self::RegistryUrl => write!(f, "registry URL cannot have a path"),
            Self::NotAList(path) => write!(f, "gh api {path} gave no list"),
            Self::GraphqlRefused => {
                write!(f, "GitHub's GraphQL API is not available in this session")
            }
            Self::BadUrl(url) => write!(f, "{url} is not a github.com pull request URL. {NAME_IT}"),
            Self::OtherHost(repo) => write!(
                f,
                "{repo} is not on github.com, and only github.com is checked"
            ),
            Self::NoBranch(cause) => write!(
                f,
                "cannot tell the pull request of the current branch: {cause}. {NAME_IT}"
            ),
            Self::Remotes(cause) => write!(f, "{cause}"),
            Self::BadRemoteUrl(cause) => write!(f, "bad URL: {cause}"),
            Self::NotGithubUrl => write!(f, "not a github.com URL"),
            Self::NotGithubHost(host) => write!(f, "host {host} is not github.com"),
            Self::NoOwnerName => write!(f, "no owner/name in its path"),
            Self::SshResolve(host, cause) => write!(f, "cannot resolve SSH host {host}: {cause}"),
            Self::NotHostName => write!(f, "not a host name"),
            Self::SshSpawn(cause) => write!(f, "cannot run ssh: {cause}"),
            Self::SshTimedOut => write!(f, "ssh timed out"),
            Self::SshFailed(status) => write!(f, "ssh -G failed, {status}"),
            Self::NoSshHostname => write!(f, "ssh -G gave no hostname"),
            Self::NoOpenPr(head) => write!(f, "no open pull request for {head}. {NAME_IT}"),
            Self::ManyOpenPrs(head) => {
                write!(f, "{head} has more than one open pull request. {NAME_IT}")
            }
            Self::TrackedRead(path, _) | Self::TrackedParse(path, _) => write!(
                f,
                "cannot read the list of tracked repositories, {}",
                path.display()
            ),
            Self::TrackedSave(path, cause) => write!(
                f,
                "cannot save the list of tracked repositories, {}: {}",
                path.display(),
                cause.plain()
            ),
        }
    }
}

/// The next step of a block that has no more specific one.
pub(super) const FIX_THE_CAUSE: &str = "Fix the cause, then retry.";

impl CheckError {
    /// The last sentence of the block for this failure.
    pub(super) fn next_step(&self) -> &'static str {
        match self {
            Self::RegistryStatus(status) | Self::ValidationStatus(status) if *status >= 500 => {
                "The fault is on the side of FidesLayer. Retry later."
            }
            Self::RegistryStatus(429) => "Retry later.",
            Self::TrackedSave(..) => "Make the folder of this file writable, then retry.",
            _ => FIX_THE_CAUSE,
        }
    }
}

impl std::error::Error for CheckError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read(_, cause) => Some(cause.as_ref()),
            Self::Token(cause) => Some(cause),
            Self::TrackedRead(_, cause) => Some(cause),
            Self::TrackedParse(_, cause) => Some(cause),
            Self::TrackedSave(_, cause) => Some(cause),
            Self::BadJson(_, cause) => Some(cause),
            Self::RegistryUnreachable(cause) | Self::RegistryAnswer(cause) => Some(cause),
            _ => None,
        }
    }
}

/// The block when tracked.json cannot be read. Never tell the user to delete it.
/// `subject`, when given, says why the repository needs the check.
pub(super) fn tracked_file_block(cause: &str, subject: Option<&str>, parse_error: bool) -> String {
    let subject = subject.map(|s| format!(" {s}")).unwrap_or_default();
    let step = if parse_error {
        "The file must be a JSON object that maps each \"owner/repo\" to its numeric repository id. Ask the user to repair or restore this file, then retry."
    } else {
        "Ask the user to make this file and its folder readable, then retry."
    };
    format!("FidesLayer merge hook blocked this merge: {cause}.{subject} {step}\n")
}

/// The block for a commit that is not the one FidesLayer checked.
pub(super) fn head_commit_mismatch(pinned: &str, checked: &str) -> String {
    format!(
        "FidesLayer merge hook blocked this merge: --match-head-commit {pinned} is not the checked commit {checked}. Retry with the approved commit.\n"
    )
}

/// The block for a commit that a System did not approve.
pub(super) fn not_approved(repo: &str, number: &str, short: &str, problems: &str) -> String {
    format!(
        "FidesLayer merge hook blocked this merge: {repo}#{number} at {short} is not approved.\n{problems}\nAgent: create and submit a FidesLayer run for this exact commit through the FidesLayer MCP server, then retry the merge.\n"
    )
}

/// The label of a System that has no name.
pub(super) const UNNAMED_SYSTEM: &str = "unnamed System";

/// One System's line of the block.
pub(super) fn problem_line(system: &str, reason: &str) -> String {
    format!("- {system}: {reason}")
}

/// The reason of an answer that has no text.
pub(super) fn http_status(status: u16) -> String {
    format!("HTTP {status}")
}

pub(super) fn with_remote_error(why: &str, err: &str) -> String {
    format!("{why}. The remotes of the directory were not read: {err}")
}

pub(super) fn with_unread_remotes(why: &str, unread: &str) -> String {
    format!("{why}. These remotes of the directory were not read: {unread}")
}

/// The subject of a block for a tracked repository.
pub(super) const TRACKED: &str = "This repository is tracked.";

/// The subject of a block for a repository the registry lists a System for.
pub(super) const HAS_SYSTEM: &str = "This repository has a System.";

pub(super) fn remote_tracked(remote: &str) -> String {
    format!(
        "{remote}, a remote of this directory, is tracked. If the merge is for another repository, name it with -R owner/repo."
    )
}

/// The block of a merge that a tracked repository blocks.
pub(super) fn blocked(why: &str, subject: &str, next: &str) -> String {
    format!("FidesLayer merge hook blocked this merge: {why}.\n{subject} {next}\n")
}

/// The warning of a merge that cannot be checked. The merge is allowed.
pub(super) fn could_not_check(why: &str) -> String {
    format!("FidesLayer merge hook could not check this merge: {why}. Allowing it.")
}
