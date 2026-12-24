# Plan: Rename to jaerbanen, and publish

## Context
The folder is called `first_game` and the game "Train Sim", which say little about it. Before it goes public on GitHub it gets a real name: **jaerbanen**, after the railway south from Stavanger. Changing it now is easy, as nobody has a link to it yet.

## Decisions
**You chose**
- The name `jaerbanen`, everywhere players see it.
- Merge to `main`, then a public GitHub repo with only `main` in it.

**Defaults I picked**
- **Spelling:** `jaerbanen` for the folder, repo, program and saved files. **Jærbanen** in the window title and README, where the letter works.
- **README explains the name** in its first line, as most people outside Norway won't know it. It already says that the game has no ties to any railway company.
- **Your settings and best results are moved by hand, once.** Only your computer has the old folder, so the game needs no code for it.
- **Not renamed:** the `TRAIN_SIM_` developer variables, the older plans in `docs/`, which describe what was true then, and the backup file.

## Changes in the project
On the existing branch `feat/public-release`, in one commit together with this plan as `docs/plan-rename.md`.

| File | Change |
|---|---|
| `Cargo.toml`, `Cargo.lock` | Package name `jaerbanen` |
| `src/main.rs` | Window title "Jærbanen" |
| `src/ground_textures.rs`, `src/rain.rs`, `src/wipers.rs` | `embedded://train_sim/...` becomes `embedded://jaerbanen/...`. The path follows the package name, and a missed one shows only when the game runs |
| `src/saved.rs` | Saved files go in `jaerbanen`; temporary test folder renamed too |
| `src/route.rs` | Temporary test folder renamed |
| `tools/landscape/src/landscape/fetch.py` | `USER_AGENT` becomes `jaerbanen-landscape/0.1` |
| `README.md` | Title, first line, and where files are saved |

## Order
1. **Rename in the code,** run all checks, commit.
2. **Merge** `feat/public-release` into `main`.
3. **Move the saved files:** `~/Library/Application Support/train_sim` to `jaerbanen`, with the game closed, and only if the new folder doesn't exist.
4. **Last check before publishing:** no Gmail address, keys or tokens in anything reachable from `main`.
5. **Publish:** create the public repo `stefanros481/jaerbanen` with a short description, and push `main` only.
6. **Rename the folder last:** `~/code/personal/first_game` to `~/code/personal/jaerbanen`. Then rebuild the map tool's `.venv`, which has the old path inside, and copy Claude's two project notes to the new folder's memory.

## Verification
- **Before the merge:** all Rust tests, clippy, `cargo fmt --check`, the map tool's tests and `uv lock --check`. A search finds no `train_sim` or `Train Sim` left outside `TRAIN_SIM_`, the older plans and the backup.
- **Pictures:** chase view in clear weather and cab in rain, to see that ground, rain and windscreen drops still load. Logs without errors.
- **After publishing:** GitHub shows the repo as public, with one branch and the MIT licence. A fresh clone into a temporary folder builds, and has the same files as `main`.
- **After the folder is renamed:** `git status` is clean, `origin` is right, and the game builds and the map tool's tests pass from the new place.
- **By hand:** start the game and see that your settings and best results are still there.

## Risks
- **This Claude session is tied to the old folder.** After step 6 you need to start again with `cd ~/code/personal/jaerbanen && claude`. It may ask again whether you trust the folder, and this conversation stays listed under the old one. Editors and terminals open in the old folder must be reopened too.
- **Publishing can't be fully undone.** The repo can be made private or deleted, but others may have copied it by then. The plans in `docs/` become public too.
- **The first build in the new folder may take longer,** if Cargo rebuilds some libraries.

## Not included
Built programs to download, automatic tests on GitHub, a new icon, and deleting the old branches or the backup.
