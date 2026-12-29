# merge-hook

Stop an AI agent's PR merge until FidesLayer approves the commit. Source available.

`merge-hook` is the local merge check library for a Claude Code hook. Before the agent runs a Bash command or an
MCP tool call, it checks whether the call merges a GitHub pull request. If it does, the hook
asks FidesLayer whether every System of the repository approved that exact
commit. If not, the merge is blocked and the agent gets the reason.

This is a local guard, not enforcement. It runs on the developer's machine, in
the agent's own hook. A command that hides `gh`, or an agent that edits its
settings, is not stopped. Enforce rules that must hold with GitHub branch
protection.

## Use

This crate is a library. It has no binary. Users install the hook through
[fideslayer/cli](https://github.com/fideslayer/cli), which owns the install,
the sign-in and the binary. Do not add the hook by hand.

The library exposes three items:

- `TokenSource`: a trait with `token()`. It returns the FidesLayer access token,
  or an `Err` text that says why there is no token. The text is shown to the user.
- `Config`: `registry_url`, `state_dir` (holds `tracked.json`) and `sign_in_hint`
  (shown when the registry refuses the sign-in).
- `run(tokens, config) -> ExitCode`: reads one agent hook event from stdin and
  writes the decision to stdout.

The hook needs `gh` (the GitHub CLI) installed and signed in. It runs `gh` to
find each pull request. If `gh` is missing, the hook says to install it. If
`gh` is not signed in, the hook says to run `gh auth login`.

## What it blocks

A merge is any `gh pr merge` call, or a `gh api` call to the merge endpoint or
a GraphQL `mergePullRequest` or `enablePullRequestAutoMerge`, including inside
chains, pipes and `bash -c`. An MCP tool call is a merge when its tool name
ends in `merge_pull_request` or `enable_pr_auto_merge`; its `owner`, `repo` and `pull_number` arguments
name the pull request. The merge detection comes from
[gh-pr-merge-hook](https://github.com/fideslayer/gh-pr-merge-hook), at the
commit that `Cargo.toml` names.
It includes the auto-merge route of Claude Code cloud sessions
(`pulls/<number>/ccr/auto_merge`).

For each merge, the hook:

1. Finds the repository, the pull request and its head commit with `gh`, in the
   directory the merge runs in. Where GitHub's GraphQL API is refused, as in
   Claude Code cloud sessions, it uses the REST API.
2. Lists the Systems of the repository in the FidesLayer registry.
3. Blocks the merge unless every System has an `approved` validation for that
   commit.

With no System, the merge is allowed. If two merges are in one command, both
are checked.

If FidesLayer cannot be reached, or the token source has no token, or the directory is
unknown, the merge is blocked only when the repository was seen before with a
System (`~/.fideslayer/tracked.json`). When the command names no repository,
the GitHub remotes of its directory count as that repository, once the lookup
of the pull request fails. A plain `GH_REPO=owner/name` in the command names the
repository instead. An SSH host alias counts, as `ssh -G` resolves it. A remote
that is not read is named in the message. A `GH_REPO` the hook cannot read (for
example `export GH_REPO=owner/name`) names the repository that gh merges in, so the
hook does not look up the directory's pull request. The message names `GH_REPO`.
The merge is blocked when a remote of the directory is tracked. Otherwise it is
allowed with a visible warning.

The library never prints a token. Each call has a timeout of 15 seconds.

## Known gaps

- Only Bash commands and MCP tools named `*merge_pull_request` or
  `*enable_pr_auto_merge` are checked. Other
  MCP tools that merge a pull request are not seen.
- An MCP merge without `pull_number` is unverified. It is blocked only when its
  repository is tracked.
- An MCP merge without `owner` or `repo` cannot count as tracked. It is allowed
  with a warning.
- A command that hides `gh` (a variable, an alias, a script file) is not seen.
- A GraphQL merge without a pull request number is unverified.
- The approval covers the head commit seen at check time. A merge with
  `--match-head-commit <sha>` is blocked when `<sha>` is not that commit. A
  merge without the flag is not pinned: a push between the check and the merge
  is not caught. The flag is not added for you, because that would change
  every normal `gh pr merge`. The REST merge endpoint has no pin check.
- Auto-merge is checked when it is enabled, at the head of that moment. A commit
  pushed later is merged without a new check.
- The registry is reached with the system's certificates. A machine with none
  cannot reach it, and only a repository seen before with a System is then
  blocked.

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

The tests use fake HTTP servers and a fake `gh`. They make no network calls.

## License

[FSL-1.1-ALv2](LICENSE): source available. You can use it for any purpose except
a competing product. Each release becomes Apache-2.0 after two years.
