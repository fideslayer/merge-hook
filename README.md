# merge-hook

Stop an AI agent's PR merge until FidesLayer approves the commit. Source available.

`merge-hook` is a Claude Code hook. Before the agent runs a Bash command or an
MCP tool call, it checks whether the call merges a GitHub pull request. If it does, the hook
asks FidesLayer whether every System of the repository approved that exact
commit. If not, the merge is blocked and the agent gets the reason.

This is a local guard, not enforcement. It runs on the developer's machine, in
the agent's own hook. A command that hides `gh`, or an agent that edits its
settings, is not stopped. Enforce rules that must hold with GitHub branch
protection.

## Install

1. Download the binary for your machine from the latest GitHub release:
   `merge-hook-aarch64-apple-darwin` (Apple silicon),
   `merge-hook-x86_64-apple-darwin` (Intel Mac) or
   `merge-hook-x86_64-unknown-linux-gnu` (Linux).
2. Make it executable and run the installer:

   ```sh
   chmod +x merge-hook-aarch64-apple-darwin
   ./merge-hook-aarch64-apple-darwin install
   ```

The hook needs `gh` (the GitHub CLI) installed and signed in. It runs `gh` to
find each pull request. If `gh` is missing, the hook says to install it. If
`gh` is not signed in, the hook says to run `gh auth login`.

`install` copies the binary to `~/.fideslayer/merge-hook`, adds one
`PreToolUse` entry to Claude Code's `settings.json` for the matcher
`Bash|mcp__.*merge_pull_request`, and
then starts sign-in in the browser. Other settings and the file mode of
`settings.json` are kept. A previous Python hook entry (`merge-hook.py`) is
replaced.

Other commands:

- `merge-hook login` signs in again. Tokens are stored in
  `~/.fideslayer/auth.json` with mode `0600`.
- `merge-hook uninstall` removes only the hook entry. It keeps the binary and
  the sign-in.

Build from source with `cargo build --release`. The binary is
`target/release/merge-hook`.

## What it blocks

A merge is any `gh pr merge` call, or a `gh api` call to the merge endpoint or
a GraphQL `mergePullRequest` or `enablePullRequestAutoMerge`, including inside
chains, pipes and `bash -c`. An MCP tool call is a merge when its tool name
ends in `merge_pull_request`; its `owner`, `repo` and `pull_number` arguments
name the pull request. The merge detection comes from
[gh-pr-merge-hook](https://github.com/fideslayer/gh-pr-merge-hook) v0.2.0.

For each merge, the hook:

1. Finds the repository, the pull request and its head commit with `gh`, in the
   directory the merge runs in.
2. Lists the Systems of the repository in the FidesLayer registry.
3. Blocks the merge unless every System has an `approved` validation for that
   commit.

With no System, the merge is allowed. If two merges are in one command, both
are checked.

If FidesLayer cannot be reached, or the hook is signed out, or the directory is
unknown, the merge is blocked only when the repository was seen before with a
System (`~/.fideslayer/tracked.json`). Otherwise the merge is allowed with a
visible warning.

The hook never prints a token. Each call has a timeout of 15 seconds.

## Known gaps

- Only Bash commands and MCP tools named `*merge_pull_request` are checked. Other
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

## Develop

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

The tests use fake HTTP servers and a fake `gh`. They make no network calls.

## Release

Push a tag `v*`. The release workflow builds the three binaries and attaches
them, with SHA-256 checksums, to a GitHub release.

## License

[FSL-1.1-ALv2](LICENSE): source available. You can use it for any purpose except
a competing product. Each release becomes Apache-2.0 after two years.
