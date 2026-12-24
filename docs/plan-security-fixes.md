# Plan: Two small fixes from the security review

## Context
A security review of `main` found no exploitable vulnerabilities, but three low-severity improvements. This plan makes the two one-line ones: a published doc shows a local home path, and the map tool lets a downloaded file decide which parser opens it.

## Changes
On a new branch `fix/security-review`, from `main`, in one commit.

| File | Change |
|---|---|
| `docs/plan-m1-train-sim.md`, line 4 | The full home path of `first_game` becomes `first_game`. The rest of the line stays |
| `tools/landscape/src/landscape/fetch.py`, line 67 | `rasterio.open(path)` becomes `rasterio.open(path, driver="GTiff")`, so only the GeoTIFF parser is used, for new and cached tiles |
| `docs/plan-security-fixes.md` | This plan, as plans live in `docs/`; without the full home path |

## Not included
- **Home path in shared binaries** (`src/route.rs:15`): waits until binaries are to be shared, as it needs a decision on how to package the assets.
- **Git history:** the old path stays in earlier commits. It shows only a username and a folder name, which is not worth a rewrite.
- **Merge and push:** only when you ask.

## Verification
1. In `tools/landscape`: `uv run pytest` passes.
2. Open all 36 cached tiles in `.cache/` through rasterio with `driver="GTiff"`: each one reads. No download needed.
3. Give the same call a small VRT file named `.tif`, in the scratchpad: it is refused, while the old call opens it.
4. A search for the home path finds nothing in tracked files.

The Rust code does not change, so the game needs no rebuild, and the assets are not regenerated.
