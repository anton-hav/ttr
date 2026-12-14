# ttr

A terminal task runner: keep console commands (`npm run dev`, `cargo watch`, `docker compose up`, …)
in collections, run them in parallel from one place, and watch their output and status there.

## Install

From the [latest release](https://github.com/anton-hav/ttr/releases/latest):

```sh
# Linux
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/anton-hav/ttr/releases/latest/download/ttr-installer.sh | sh
# Windows (PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/anton-hav/ttr/releases/latest/download/ttr-installer.ps1 | iex"
```

## Use

Start `ttr` in a project folder. On the left are **Tasks** (the collections) and **Files** (the
scripts); on the right, the editor and the output.

1. In Files, `a` makes a script, `web/dev`, and opens it in the editor (vim keys).
2. In Tasks, `A` adds a collection, `a` adds a script to it — the Script field completes with Tab.
3. `r` runs the task under the cursor, or every task of the collection; `s` stops, `R` restarts.

- `Space` — leader: a popup shows what can follow.
- `:` — command line with completion: `:run web/dev`, `:runall web`, `:edit web/dev`, `:stopall`, `:q`.
- `?` — every key, `F1` — how it all works.

**Scripts** are `.sh` files in the data directory's `scripts/` folder, run by `sh -c` whole, or
`.ps1` files, run by PowerShell (`pwsh`, or Windows PowerShell), with completion of cmdlets and
their parameters. One script can be in many collections. `# include: common/setup` at the top runs another script first,
in the same shell (its variables are there for the rest), with a status of its own:

```sh
# include: common/setup
# dir: frontend
# env: PORT=3000
npm run dev
```

**Collections** are kept in `collections.toml`. Where a task runs and with what variables comes from
three levels, each over the one before: the script's `# dir:` / `# env:`, the collection's
parameters, the item's (`e` sets them, `v` the variables). An empty directory is the level before's, a relative one is
against it; with none anywhere, the folder ttr was started in.

```toml
[[collection]]
name = "web"
dir = "~/proj"
env = { NODE_ENV = "development" }

[[collection.item]]
script = "web/dev.sh"
dir = "frontend"          # ~/proj/frontend
env = { PORT = "3000" }
```

The data directory is asked for on the first start (default `~/.local/share/ttr`,
`%APPDATA%\ttr\data` on Windows). `:datadir` / `ttr --data-dir` say where it is, and with a path
move it; `TTR_DIR` overrides it. It also holds `config.toml` with the settings.

## Develop

```sh
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Release: update `CHANGELOG.md`, bump `version` in `Cargo.toml`, `git tag vX.Y.Z && git push --tags`.
cargo-dist builds Linux and Windows artifacts and publishes them as a GitHub release of this
repository. Contributing: [CONTRIBUTING.md](CONTRIBUTING.md).
