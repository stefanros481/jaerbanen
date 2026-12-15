# Plan: Train Simulator, Milestone 1 (track + keyboard-controlled train)

## Context
Build a high-resolution train simulator on a MacBook Air M4 without Blender or Unreal. Decisions: **Rust + Bevy** (native Metal via wgpu), **procedural geometry in code** (no external modelling tools), **simple arcade physics** for the first milestone. Project dir `/Users/stefan/code/personal/first_game` is empty (only `docs/`), not a git repo, and Rust is not installed.

Milestone goal: a simple rail line (curved loop) with a locomotive + carriages you drive with the keyboard, chase camera, PBR lighting, HUD showing speed.

## Prerequisites (setup step)
1. `git init`, then create branch `feat/m1-track-and-train` (never develop on `main`).
2. Install Rust: `curl https://sh.rustup.rs | sh` (user to confirm), stable toolchain, aarch64-apple-darwin.
3. Copy this plan to `docs/plan-m1-train-sim.md` (project rule: plans live in `/docs`).
4. Check the latest Bevy release on crates.io / Context7 before pinning (APIs used: `Mesh3d`, `MeshMaterial3d<StandardMaterial>`, `Camera3d`, `ButtonInput<KeyCode>`, `Mesh::new(TriangleList, ..)`).

## Project layout
```
Cargo.toml            # bevy pinned; dev profile opt-level=1, deps opt-level=3
src/main.rs           # App setup, plugins
src/track.rs          # Track spline + sampling (position/tangent at distance s)
src/track_mesh.rs     # Procedural ballast, sleepers, rails (extruded along spline)
src/train.rs          # Locomotive/carriage meshes, bogie placement along track
src/controls.rs       # Keyboard -> throttle/brake/reverse
src/physics.rs        # Arcade longitudinal dynamics
src/camera.rs         # Chase camera + cab/free toggle
src/hud.rs            # Speed/throttle text UI
src/world.rs          # Ground, sky, sun light, shadows
docs/                 # plans
```

## Design
- **Track:** closed Catmull-Rom spline through control points, pre-sampled into an arc-length table so `position(s)` and `tangent(s)` are O(log n). Banking/gradient deferred.
- **Track mesh:** extrude rail profile (I-beam cross-section) along spline at 1435 mm gauge; sleepers instanced every ~0.6 m; trapezoid ballast bed. Real-world scale (metres) for "high resolution" feel; use PBR materials (metallic rails, rough ballast) with procedural noise textures generated in code.
- **Train:** locomotive built from boxes/cylinders/extruded profiles (body, cab, nose, chimney/pantograph, wheels); carriages share a generator. Each vehicle has two bogie positions sampled on the track at `s` and `s - bogie_spacing`; body yaw/pitch from the line between them, so cars follow curves correctly. Train state: single scalar distance `s` along track + consist offsets.
- **Physics (arcade):** `a = throttle*max_accel - brake*max_brake - drag(v)`; clamp at 0 when braking; direction via reverser. Speed in m/s, shown in km/h.
- **Controls:** W/S throttle up/down (notched, smooth), Space brake, R reverser, C camera cycle, Esc quit.
- **Rendering:** MSAA 4x (or TAA), HDR + tonemapping, directional sun with cascaded shadows, SSAO and bloom optional; window resizable, high-DPI.
- **Reuse:** all from Bevy built-ins (`Cuboid`, `Cylinder`, `Extrusion`, `CubicCardinalSpline`/`CubicCurve` for spline) rather than custom math where available.

## Verification
- `cargo run --release`: window opens on Metal, 60+ fps on M4.
- Manual: throttle accelerates, brake stops, reverse works, train follows curve loop with carriages tracking rails without clipping; HUD speed matches.
- Unit tests (`cargo test`): spline arc-length sampling (closed loop length consistency, tangent continuity), physics (accel/brake/stop never negative speed past zero).
- `cargo clippy` and `cargo fmt --check` clean.

## Later milestones (out of scope now)
Gradients/banking, switches/signals, sound, terrain + scenery, realistic physics (tractive effort curves, brake pipe), glTF import for better models, route editor.
