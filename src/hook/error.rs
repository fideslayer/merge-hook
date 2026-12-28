//! Why a merge could not be checked. Each message says the cause and, where
//! there is one, the next step.

use std::fmt;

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
    /// What `gh` wrote to stderr, or its exit code.
    GhFailed(String),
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
    /// A file to save has no folder or no name.
    BadSavePath(&'static str),
    Token(String),
    SignInRefused(String),
    /// The status of the systems lookup, and the `error` text of its answer.
    RegistryStatus(u16, Option<String>),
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
    NoBranch(String),
    /// The remotes of the directory cannot be listed.
    Remotes(String),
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
            Self::GhFailed(why) => write!(f, "{why}"),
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
            Self::BadSavePath(what) => write!(f, "{what}"),
            Self::Token(why) => write!(f, "{why}"),
            Self::SignInRefused(hint) => write!(f, "{REFUSED_SIGN_IN}, {hint}"),
            Self::RegistryStatus(status, text) if *status >= 500 => write!(
                f,
                "FidesLayer failed: its systems lookup returned HTTP {status}{}",
                with_text(text.as_deref())
            ),
            Self::RegistryStatus(status, text) => write!(
                f,
                "the systems lookup returned HTTP {status}{}. Check your FidesLayer access and the registry URL",
                with_text(text.as_deref())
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
        }
    }
}

/// The next step of a block that has no more specific one.
pub(super) const FIX_THE_CAUSE: &str = "Fix the cause, then retry.";

impl CheckError {
    /// The last sentence of the block for this failure.
    pub(super) fn next_step(&self) -> &'static str {
        match self {
            Self::RegistryStatus(status, _) if *status >= 500 => {
                "The fault is on the side of FidesLayer. Retry later."
            }
            _ => FIX_THE_CAUSE,
        }
    }
}

/// The registry's text in parentheses, or nothing when it gave none.
fn with_text(text: Option<&str>) -> String {
    match text {
        Some(text) if !text.is_empty() => format!(" ({text})"),
        _ => String::new(),
    }
}

impl std::error::Error for CheckError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read(_, cause) => Some(cause.as_ref()),
            Self::BadJson(_, cause) => Some(cause),
            Self::RegistryUnreachable(cause) | Self::RegistryAnswer(cause) => Some(cause),
            _ => None,
        }
    }
}
