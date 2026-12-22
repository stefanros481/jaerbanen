# Plan: Better image quality, first round

## Context
The image is sharp (Retina size, 4x MSAA) but plain: one flat sky colour, ground without texture, nothing for metal and water to reflect, and stepped shadow edges. This round improves light, shadows and ground. Driving, scoring, timetable and signal rules do not change.

"Better" is judged on pictures from the same places before and after. The limit is the frame rate.

## Baseline (M4, 2560 x 1440, no frame limit, one run each)

| View | 1300 m | 3000 m |
|---|---|---|
| Chase | 10.31 ms | 8.70 ms |
| Cab | 9.82 ms | 8.39 ms |

60 fps allows 16.7 ms. Full screen (2880 x 1864) has about 45% more pixels, so the target here is **at most 12 ms** at 2560 x 1440.

## Decisions
- Textures are generated in code, as windows and ballast already are. No new files or dependencies.
- MSAA stays on. SSAO needs it off, and TAA in its place may smear the overhead wires, so both are left out.
- Signal lamps must stay as easy to read as today, in every view.

## Steps
Each is one commit, made by its own agent in its own worktree. Shared files get only small changes.

1. **Sky and light** (`src/sky.rs`): sky with gradient and clouds, haze that matches it at the horizon, warmer sun against cooler shade, and sky reflections on rails, paint and water. Owns the sun's direction, colour and strength, the ambient light, fog, exposure and tone mapping.
2. **Shadows** (`src/shadows.rs`): shadow map size, cascades, bias and filtering, so that edges are not stepped and shadows do not stop visibly at 150 m. Owns only these settings, not the sun itself.
3. **Ground** (`src/ground_textures.rs`): grass, asphalt, platform and ballast textures with mipmaps, and variation that hides the repeats. Owns the materials and texture coordinates of terrain, roads, platforms and ballast.

## Checks
- `cargo test` and clippy pass after each step.
- Pictures from chase 1300 m, cab 3000 m, trackside 2200 m and orbit, and a signal seen from the cab.
- Frame times are measured by the orchestrator alone, one at a time: agents working at once would disturb each other's numbers.
- If the target is missed, shadow distance is cut first.

## Not included
Trees, building materials and window reflections (second round), SSAO, TAA, higher resolution.
