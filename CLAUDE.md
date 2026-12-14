# ttr

A TUI task runner in Rust (ratatui): collections of console tasks (`npm run dev` and the like),
run in parallel from one place, with their output and status in the app. UX and code style follow
tbd (`anton-hav/tbd`): leader key with a which-key popup, `:` command line with completion, vim-like
keys, keymap and help generated from `keymap.rs` / `help_text.rs`. Chat with the user in Russian.

- Decisions and why: `docs/DECISIONS.md` — read it before changing how things work, and add to it
  when a choice is made. What is planned is in GitHub issues (`gh issue list`); work goes through
  branches and pull requests to `main`, see `CONTRIBUTING.md`.
- Crates: `core` (data directory, task files, settings, runner, output buffer), `ui` (widgets,
  the vim editor taken from tbd), `app` (the binary `ttr`).
- Scripts are files: `<data dir>/scripts/**/*.sh` (header: `# include:`, `# dir:`, `# env:`);
  collections are `<data dir>/collections.toml`, items reference scripts and override the
  collection's dir/env, which override the script's. Manual testing: `dev/sandbox/sandbox.sh`.
- Platforms: Linux and Windows 11 — no platform-specific code without cfg.
- Before committing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`.
- Releases (the owner only): cargo-dist, `git tag vX.Y.Z && git push --tags`; artifacts go to the
  GitHub release of this repository. Update `CHANGELOG.md` first.
- **Only English in the project**: UI strings, code comments, identifiers, docs, commit messages.
