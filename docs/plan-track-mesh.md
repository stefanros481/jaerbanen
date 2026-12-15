# Plan: Track mesh (rails, sleepers, ballast)

## Context
Step 2 of Milestone 1 (see `docs/plan-m1-train-sim.md`). Done so far (commit `2f42f0f`): Bevy 0.20.1 scaffold and `Track` spline in `src/track.rs` (`closed_loop`, `length`, `wrap`, `position(s)`, `tangent(s)`, 4 passing tests). The scene still shows a flat ground plane and a placeholder red block. Goal now: generate a visible, real-scale railway along the spline, procedurally, with no external assets, so the train has something to run on.

## Branching / housekeeping
- Work on a new branch `feat/track-mesh` cut from `main` (never develop on `main`).
- Copy this plan to `docs/plan-track-mesh.md` first (project rule: plans live in `/docs`).
- Before coding, check Bevy 0.20 APIs with Context7: `Mesh::new` + `with_inserted_attribute` / `with_inserted_indices`, `Image` creation with repeat `ImageSampler`, `StandardMaterial` fields (`metallic`, `perceptual_roughness`, `base_color_texture`).

## Files
- **new** `src/track_mesh.rs`: pure mesh builders + a `spawn_track` function.
- **edit** `src/track.rs`: add `Track::right(s)` (horizontal unit vector `tangent x Y`, normalised) and `Track::demo_loop()` (control points for the test route). Reuse existing `position`/`tangent`/`length`; add no new sampling code.
- **edit** `src/main.rs`: `mod track_mesh;`, build `Track`, store as `Resource`, call `spawn_track`, drop the placeholder block, move the camera to look along the track, lower ground to y = -0.05 to avoid z-fighting with ballast.

## Design (units: metres, Y up)
- **Frame at distance s:** `p = position(s)`, `r = right(s)`, `up = Y`. Cross-section profiles are 2D points `(x across, y up)` mapped to `p + r*x + up*y`.
- **Generic extrusion helper** `extrude(profile, closed, track, step, uv_scale) -> Mesh`: sweep a 2D profile along the loop every `step` m (0.5 m; denser where curvature is high is a later refinement), joining the last ring to the first so the loop closes with no seam. Per-vertex normals from profile edge normals (flat shading per edge, so duplicate verts at corners). UVs: u across the profile, v = `s / tile_size`.
- **Ballast:** trapezoid, 3.6 m wide at the base, 2.4 m wide at the top, 0.35 m high, top at y = 0.30.
- **Rails (x2):** simplified I-beam (head, web, foot, about 0.15 m tall and 0.07 m foot width), centred at x = ±0.7175 m (1435 mm gauge), foot sitting on the sleepers at y = 0.30 + 0.20 (sleeper height).
- **Sleepers:** one merged mesh (not one entity each) for a single draw call. Box 2.6 m x 0.25 m x 0.2 m, every 0.6 m of `s`, oriented by the local frame (so they fan correctly on curves). About 1.7 vertices-per-metre budget is trivial for the M4.
- **Materials:** rails `metallic 0.9, roughness 0.35`, dark steel; sleepers brown, roughness 0.9; ballast grey, roughness 0.95 with a procedurally generated 256x256 noise `Image` (hash noise, repeat sampler) as `base_color_texture`, tiled every 2 m.
- **Demo route:** about 8 control points forming an oval with one gentle S-bend, 120-200 m radius-scale, roughly 1.2 km long, minimum curve radius >= 100 m so the geometry doesn't self-intersect.
- Shadows: ballast/sleepers/rails cast and receive (default on).

## Verification
- `cargo test` (new, pure functions, no GPU):
  - `extrude` index values all `< vertex_count`; triangle count = `ring_count * profile_edges * 2`.
  - Distance between the two rail centrelines = 1.435 m (within 1 mm) at several `s`, including mid-curve.
  - Sleeper count = `floor(length / 0.6)` and consecutive sleeper spacing about 0.6 m.
  - Normals are unit length; the closing ring matches the first ring (no seam gap).
  - Existing 4 spline tests still pass.
- `cargo clippy` and `cargo fmt --check` clean.
- `cargo run`: user sees rails + sleepers + ballast forming a closed loop, no gaps/twists at the seam, no z-fighting, sleepers fan out on curves, 60+ fps. Ask the user for a screenshot (I can't see the window myself).
- Commit on the branch, then merge to `main` only when the user asks.

## Risks / open items
- Self-intersecting or twisted extrusion if the route radius is too tight: mitigated by the radius floor and test.
- Texture tiling needs the sampler set to `Repeat`; verify the Bevy 0.20 API.
- A flat (no banking/gradient) track is intentional; gradients and banking come later.
- The next step after this one is the train meshes and bogie placement (`src/train.rs`).
