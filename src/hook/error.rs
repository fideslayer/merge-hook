//! Why a pull request lookup failed. Each message says the cause and, where
//! there is one, the next step.

use std::fmt;

/// The next step when the pull request cannot be told from the call.
const NAME_IT: &str = "Merge with the pull request number and -R owner/repo.";

#[derive(Debug)]
pub enum LookupError {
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

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

impl std::error::Error for LookupError {}
