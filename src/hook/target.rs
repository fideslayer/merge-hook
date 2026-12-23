//! The directory a merge runs in. Anything not certain is `None`.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

static DIR_WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(cd|pushd|popd)\b").expect("valid regex"));

/// `cwd` is the event's directory. `cd` is the library's directory before the
/// merge. A single plain `cd` is followed. Chains, subshells, pushd/popd and
/// dynamic paths are unknown.
pub fn merge_dir(cwd: Option<&str>, command: &str, cd: Option<&str>) -> Option<PathBuf> {
    match (DIR_WORDS.find_iter(command).count(), cd) {
        (0, _) => cwd.map(PathBuf::from),
        (1, Some(target)) if simple(command) && plain(target) => {
            let path = Path::new(target);
            if path.is_absolute() {
                Some(path.to_path_buf())
            } else {
                cwd.map(|dir| Path::new(dir).join(path))
            }
        }
        _ => None,
    }
}

fn simple(command: &str) -> bool {
    !command.contains(['(', ')', '`'])
}

fn plain(target: &str) -> bool {
    !target.is_empty() && target != "-" && !target.contains(['$', '`', '*', '?', '[', '{', '~'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_cd_uses_event_cwd() {
        assert_eq!(
            merge_dir(Some("/work"), "gh pr merge 5", None),
            Some(PathBuf::from("/work"))
        );
    }

    #[test]
    fn cd_is_joined_to_event_cwd() {
        assert_eq!(
            merge_dir(Some("/work"), "cd repo && gh pr merge", Some("repo")),
            Some(PathBuf::from("/work/repo"))
        );
    }

    #[test]
    fn absolute_cd_is_used() {
        assert_eq!(
            merge_dir(Some("/work"), "cd /srv/api; gh pr merge", Some("/srv/api")),
            Some(PathBuf::from("/srv/api"))
        );
    }

    #[test]
    fn dynamic_and_chained_cd_are_unknown() {
        assert_eq!(
            merge_dir(
                Some("/w"),
                "cd $HOME/api && gh pr merge 5",
                Some("$HOME/api")
            ),
            None
        );
        assert_eq!(
            merge_dir(Some("/w"), "cd a && cd b && gh pr merge 5", Some("b")),
            None
        );
        assert_eq!(
            merge_dir(Some("/w"), "(cd a && gh pr merge 5)", Some("a")),
            None
        );
        assert_eq!(merge_dir(Some("/w"), "cd && gh pr merge 5", None), None);
    }

    #[test]
    fn missing_event_cwd_is_unknown_without_cd() {
        assert_eq!(merge_dir(None, "gh pr merge 5", None), None);
    }
}
