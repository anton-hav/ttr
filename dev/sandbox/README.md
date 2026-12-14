# Development sandbox

Sample scripts and collections for developing and manually testing ttr. Every script in `scripts/`
only prints and sleeps: no network, no files written, no sudo, nothing outside this folder. Your
own data directory is not touched.

## Quick start

```sh
dev/sandbox/sandbox.sh          # build ttr and start it on the sandbox collections
dev/sandbox/sandbox.sh reset    # put the samples back after changing them in ttr
```

ttr starts in `dev/sandbox` with `TTR_DIR=dev/sandbox/.state` (git-ignored; `scripts/` and
`collections.toml` are copied there on the first run), so what you add, edit or delete in ttr
changes only the copy. Tasks without a directory run in `dev/sandbox`, and `frontend` / `api` are
relative to it. Linux, or Windows with Git installed: the scripts are `sh`, and ttr finds Git's;
the `.ps1` ones need PowerShell (`pwsh`).

## What to try

| Collection | Task | Shows |
|---|---|---|
| web | api | **includes** `common/setup`: a part of its own with a status, and the variables it set |
| web | build | a `\r` progress bar, succeeds |
| web | dev | a never-ending dev server log, in `frontend/`, `PORT` from the item |
| checks | countdown | ✓ after 10 seconds |
| checks | multi-step | a script of several lines: `set -e`, `for`, `if` |
| checks | quick | no directory anywhere: prints `dev/sandbox` |
| checks | tests (fail) | ✗ with `exit 2`, an error on stderr |
| output | colors | 16/256/true colors, attributes, tabs, wide chars, OSC dropped |
| output | env, long line, progress | the env, `w` wrapping, `\r` |
| params | collection level | one script, `params/show`, with the collection's `dir = frontend` and `LEVEL` |
| params | item level | the same script; the item's `dir = ../api` (against the collection's) and `LEVEL` win |
| edge cases | children | three background workers: a stop ends them all (`pgrep -f "alive (pid"`) |
| edge cases | flood | 50000 lines fast: only `max_lines` stay, the UI keeps up |
| edge cases | include fails | its include returns 4: ✗, and the script itself doesn't run |
| edge cases | missing folder | the script's own `# dir:` doesn't exist: ✗ can't start |
| edge cases | stubborn | ignores SIGTERM: killed after `stop_timeout_secs`, or by a second `s` |
| edge cases | unknown command | ✗ exit 127 from the shell |
| package.json | hello, count, fails | scripts of `frontend/package.json` chosen as tasks (`e` on the collection, Package): run with `npm run`, the hook first; `fails` exits 4 |
| powershell | hello | a `.ps1` script, if PowerShell is installed: includes `powershell/setup`, its variable and function |
| powershell | fails | ✗ exit 3 from the last program it ran |

Some things to check:

- `r` on `web` runs its three tasks at once; `Space S` stops everything.
- `e` on a collection or a task: its directory and variables; Tab completes folders. `v`: the
  variables alone, one per row; paste a `.env` block there.
- In Files, `a` makes a script; type `# include: ` in it and a list of scripts comes up. `c` adds the
  script to a collection, where the Script field completes too.
- `Enter` on a task opens its script above the output; `Space r` saves and runs it. `Space s v`
  selects the block under the cursor, `Space s s` saves it as a new script.
- `n` on a script in Files renames it; the collections follow.
- In the output: scroll up with `k` (following stops), `G` follows again, `/request 1` then `n` `N`.
- `:datadir` says where the files are (`.state`, set by `TTR_DIR`).
- `:q` with tasks running asks, then stops them.
