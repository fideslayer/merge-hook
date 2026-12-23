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
    /// An answer of `gh` or the registry without a value the check needs.
    Missing(&'static str),
    /// Which pull request or directory a merge targets cannot be told.
    UnknownTarget(&'static str),
    Token(String),
    SignInRefused(String),
    RegistryStatus(u16),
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
            Self::Missing(what) => write!(f, "{what}"),
            Self::UnknownTarget(what) => write!(f, "cannot tell {what}"),
            Self::Token(why) => write!(f, "{why}"),
            Self::SignInRefused(hint) => write!(f, "{REFUSED_SIGN_IN}, {hint}"),
            Self::RegistryStatus(status) => write!(f, "systems lookup returned HTTP {status}"),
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
            Self::NoOpenPr(head) => write!(f, "no open pull request for {head}. {NAME_IT}"),
            Self::ManyOpenPrs(head) => {
                write!(f, "{head} has more than one open pull request. {NAME_IT}")
            }
        }
    }
}

impl std::error::Error for CheckError {}
