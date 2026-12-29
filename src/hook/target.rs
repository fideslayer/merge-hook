//! The directory a merge runs in. Anything not certain is `None`.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::rest;

static DIR_WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(cd|pushd|popd)\b").expect("valid regex"));

static GH_REPO_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*(?:\w+=\S+\s+)*GH_REPO=("[^"]*"|'[^']*'|\S+)(?:\s|$)"#).expect("valid regex")
});

/// A command that starts with `gh`, after any `NAME=value` prefixes.
static GH_FIRST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:\w+=\S+\s+)*gh\s").expect("valid regex"));

/// A quoted `--body`, `--title`, `--subject`, `-b` or `-t` value. Its text is not a directory change.
static QUOTED_FLAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|\s)(?:--(?:body|title|subject)|-[bt])(?:=|\s+)("[^"]*"|'[^']*')"#)
        .expect("valid regex")
});

/// The repository a `GH_REPO=...` prefix names, when it is a plain value and the command is one simple call.
pub fn gh_repo_prefix(command: &str) -> anyhow::Result<Option<String>> {
    if command.contains([';', '&', '|', '(', ')', '<', '>', '\n']) {
        return Ok(None);
    }
    let Some(caps) = GH_REPO_WORD.captures(command) else {
        return Ok(None);
    };
    let raw = &caps[1];
    let value = raw.trim_matches(['"', '\'']);
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c));
    if !plain {
        return Ok(None);
    }
    rest::slug(value).map(Some)
}

/// `cwd` is the event's directory. `cd` is the library's directory before the
/// merge. A single plain `cd` is followed. Chains, subshells, pushd/popd and
/// dynamic paths are unknown.
pub fn merge_dir(cwd: Option<&str>, command: &str, cd: Option<&str>) -> Option<PathBuf> {
    let text = without_flag_values(command);
    match (DIR_WORDS.find_iter(&text).count(), cd) {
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

/// The command with each quoted flag value blanked, so its words are not a
/// directory change. Only when the command has no other quote, and the value
/// holds no `$`, backtick or `\`: then the quotes match the shell's exactly.
/// Only one `gh` call: `watch -t "cd x && ..."` runs its quoted value as a script,
/// and a chain (`gh a && watch -t "cd x ..."`) can run a directory change too.
fn without_flag_values(command: &str) -> Cow<'_, str> {
    let quotes = command.matches(['"', '\'']).count();
    if quotes != 2 || command.contains('\\') || !GH_FIRST.is_match(command) {
        return Cow::Borrowed(command);
    }
    let blanked = QUOTED_FLAG.replace_all(command, |caps: &regex::Captures| {
        let value = &caps[1];
        if value.contains(['$', '`']) {
            caps[0].to_owned()
        } else {
            " ".to_owned()
        }
    });
    if blanked.contains([';', '&', '|', '(', ')', '<', '>', '\n', '`']) {
        return Cow::Borrowed(command);
    }
    blanked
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

    #[test]
    fn gh_repo_prefix_names_its_repository() {
        assert_eq!(
            gh_repo_prefix("GH_REPO=acme/api gh api -X PUT x").unwrap(),
            Some("acme/api".to_owned())
        );
        assert_eq!(
            gh_repo_prefix("GH_REPO=github.com/acme/api gh api").unwrap(),
            Some("acme/api".to_owned())
        );
    }

    #[test]
    fn unsafe_or_unparsed_gh_repo_names_nothing() {
        for command in [
            "GH_REPO=$X gh api x",
            "GH_REPO=a/b; gh api x",
            "export GH_REPO=acme/api",
            "echo $GH_REPO; gh api x",
        ] {
            assert_eq!(gh_repo_prefix(command).unwrap(), None, "{command}");
        }
    }

    #[test]
    fn quoted_flag_values_are_not_directory_changes() {
        for command in [
            "gh pr merge 5 --body \"cd x\"",
            "gh pr merge 5 -b 'pushd y'",
            "gh pr merge 5 --title=\"cd x\"",
        ] {
            assert_eq!(
                merge_dir(Some("/work"), command, None),
                Some(PathBuf::from("/work")),
                "{command}"
            );
        }
    }

    #[test]
    fn chained_wrapper_quoted_cd_is_a_directory_change() {
        for sep in [" && ", " ; ", " | ", " || ", " & ", "\n"] {
            let command = format!("gh auth status{sep}watch -t \"cd /x && gh pr merge 5\"");
            assert_eq!(
                merge_dir(Some("/work"), &command, Some("/x")),
                Some(PathBuf::from("/x")),
                "{command}"
            );
        }
    }

    #[test]
    fn quoted_flag_of_a_wrapper_is_a_directory_change() {
        assert_eq!(
            merge_dir(
                Some("/work"),
                "watch -t \"cd /x && gh pr merge 5\"",
                Some("/x")
            ),
            Some(PathBuf::from("/x"))
        );
    }

    #[test]
    fn a_substitution_in_a_flag_value_stays_unknown() {
        assert_eq!(
            merge_dir(
                Some("/work"),
                "gh pr merge 5 --body \"$(cd /x; gh pr merge 6)\"",
                None
            ),
            None
        );
    }

    #[test]
    fn cd_inside_bash_c_still_counts() {
        assert_eq!(
            merge_dir(
                Some("/work"),
                "bash -c \"cd repo && gh pr merge 5\"",
                Some("repo")
            ),
            Some(PathBuf::from("/work/repo"))
        );
    }
}
