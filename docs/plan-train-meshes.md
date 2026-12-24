# Plan: Train meshes and bogie placement

## Context
Next step of Milestone 1 (see `docs/plan-m1-train-sim.md`). `main` (commit `e537f4b`) has the Bevy scaffold, the `Track` spline (`src/track.rs`) and the procedural track mesh (`src/track_mesh.rs`). The scene shows an empty railway. Goal: a **modern electric locomotive + 4 carriages**, built procedurally ("solid blocks plus key details"), sitting on the rails and following the curves correctly. Driving (physics, keyboard) is the next plan; this step only needs the train to be placeable at any distance `s` and visible.

User choices: modern electric loco, loco + 4 carriages, solid blocks plus key details.

## Branching / housekeeping
- New branch `feat/train-meshes` from `main` (never develop on `main`).
- First action: copy this plan to `docs/plan-train-meshes.md` (project rule: plans live in `/docs`).

## Files
- **new** `src/mesh_data.rs`: move `MeshData` (push_vertex, push_quad, append, into_mesh) out of `track_mesh.rs`; add shared builders:
  - `push_oriented_box(centre, x_axis, y_axis, z_axis, half_extents)`. `sleepers_data` is refactored to call it (existing tests guard against regression).
  - `push_prism(side_profile_zy, x_min, x_max)`: extrude a CCW (z, y) polygon across x; used for the body with a sloped nose.
  - `push_cylinder(centre, axis, radius, length, segments)`: smooth side normals, flat caps; used for wheels, axles, flanges.
- **new** `src/train.rs`: dimension constants, vehicle mesh builders, `Train` resource, `spawn_train`, `place_vehicles` / `advance_train` systems, pure `vehicle_pose` helper.
- **edit** `src/track_mesh.rs`: use `mesh_data`; make `RAIL_TOP` a `pub const` (= `BALLAST_TOP + SLEEPER_HEIGHT + 0.17` = 0.67 m, the head of the rail).
- **edit** `src/main.rs`: `mod mesh_data; mod train;`, call `spawn_train`, register systems, move the camera to frame the train.

## Design (metres, Y up, vehicle-local: +X right, +Y up, front = -Z)
- **Locomotive** (20.0 m long, 3.0 m wide, 4.2 m high above rail head): body prism with a raked, sloped nose at each end and a roof step; driver cab windows and side windows as thin dark inset boxes proud of the body (separate dark material); roof with a pantograph (base frame, two diagonal arm boxes, collector head bar), roof vents; skirt/undercarriage boxes; headlight and tail-light boxes; buffers/coupler at each end. Livery: body colour + stripe.
- **Carriage** (24.0 m long, 2.9 m wide, 3.8 m high): box body with slightly rounded roof (prism profile), a row of window insets per side, door recesses, roof strip, skirt, coupler ends.
- **Bogies** (shared builder): frame boxes, 2 axles at 2.6 m wheelbase, 4 wheels each. Wheel = tread cylinder (r 0.46 m, 0.13 m wide) + flange disc (r 0.50 m, 0.03 m) at x = ±0.7175 m. Wheel tread bottom touches the rail head (`RAIL_TOP`).
- **Bogie pivots:** loco +/-6.0 m from centre, carriage +/-8.5 m.
- **Consist layout:** loco leads, then 4 carriages; 1.0 m coupling gap between vehicle ends. Centre offsets behind the head are computed from vehicle lengths.
- **Entities:** per vehicle a root (`Vehicle { centre_offset, bogie_half }`) with children: painted body mesh, dark detail mesh, wheel/steel mesh (3 meshes per vehicle type merged by material; type meshes built once and shared by handle across the 4 identical carriages). Bogies are part of the vehicle meshes for now (fixed to the body); separate swivelling bogie entities are a later refinement.
- **Placement (reuse `Track::position/tangent/right`):** `vehicle_pose(track, s_centre, bogie_half) -> (Vec3, Quat)`: front bogie at `s_centre + bogie_half`, rear at `s_centre - bogie_half`, positions lifted by `RAIL_TOP`; root position = midpoint, forward = normalised (front - rear), right = `forward x Y`, rotation `Quat::from_mat3(Mat3::from_cols(right, Y, -forward))`. Because each bogie sits on the spline, carriages track curves; no gradients yet so pitch is 0.
- **Train state:** `Train { head_s: f32, speed: f32 }` resource. `advance_train` integrates `head_s += speed * dt` (wrapped by `Track::wrap`); initial `speed = 8 m/s` is a **temporary demo creep** so we can see curve following. It is replaced by the physics/controls step. `place_vehicles` runs every frame in `Update` and writes each root's `Transform`.
- **Rendering:** reuse existing sun/shadows; materials: painted (`metallic 0.3, roughness 0.45`), dark glass/detail (`roughness 0.2`), steel wheels (`metallic 0.9, roughness 0.4`).
- **Camera:** temporarily placed beside and above the loco start (static), looking at it, so the train is visible; chase camera comes later.

## Verification
- `cargo test` (pure functions, no GPU):
  - Winding matches normals and normals are unit length for every new builder (box, prism, cylinder) and for assembled loco/carriage data (extend the existing winding test pattern in `track_mesh.rs`).
  - Loco bounding box: length ~20 m (+/-0.2), width <= 3.0, height ~4.2 m above its origin; carriage likewise.
  - Wheels: minimum y of the wheel mesh equals 0 relative to the rail head; wheel x positions at +/-0.7175 m; 4 axles/8 wheels per vehicle... (2 bogies x 2 axles x 2 wheels).
  - `vehicle_pose`: on a straight, forward equals the tangent; on the demo loop the rotation is orthonormal, right-handed, `up` equals `Y`; both bogie points lie on the track.
  - Coupling gap: for every sampled `head_s` over a full lap of `demo_loop`, the distance between adjacent vehicles' end anchors stays within 0.5-1.5 m (catches overhang/geometry errors at the 100 m minimum radius).
  - Existing 12 tests still pass after the `mesh_data` refactor.
- `cargo clippy --all-targets` and `cargo fmt --check` clean.
- `cargo run`: train visible on the rails, wheels sit on the railheads, creeps around the loop with all 5 vehicles following the curves, no clipping into the rail or visible gaps at couplings; 60+ fps. User supplies a screenshot (the window is not visible to me).
- Commit on the branch; merge to `main` only when the user asks.

## Risks / open items
- Procedural detail takes tuning by eye; expect one or two visual iterations after the user's screenshot.
- Overhang on tight curves: 24 m carriages on 100 m radius swing the body ends ~0.7 m off-centre (mid-ordinate approx 0.36 m); fine for the 3 m wide vehicle on a 3.6 m ballast bed, but checked in the coupling test and by eye.
- The temporary auto-creep (`Train.speed = 8`) must be removed or replaced in the physics step.
- Next steps after this: arcade physics + keyboard controls, chase camera, HUD.
