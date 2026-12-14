# Contributing

- Work in a branch and open a pull request to `main`. `main` takes changes only through pull
  requests, and each needs the approval of the owner (`.github/CODEOWNERS`). Branches other than
  `main` are yours to merge into as you like.
- Planned work is in the issues; take one, or open one before something large.
- Before pushing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`. CI runs the same on Linux and Windows.
- Only English in the project: UI strings, comments, identifiers, docs, commit messages.
- Keys, commands and help live in `crates/app/src/keymap.rs` and `help_text.rs`; tests check that
  they agree. Why things are as they are: `docs/DECISIONS.md`.
- Manual testing: `dev/sandbox/sandbox.sh` starts ttr on harmless sample scripts.
- Releases are made by the owner (tags `v*`).
