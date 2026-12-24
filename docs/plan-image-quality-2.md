# Plan: Better image quality, second round

## Context
The first round (`docs/plan-image-quality.md`) improved sky, shadows and ground. What now looks plain is what stands on the ground: trees are single-colour cones, walls and roofs are flat colours, and all windows are the same matt dark blue. This is item 3 in `docs/roadmap.md`: trees, building materials and window reflections. Driving, timetable, scoring and signals do not change.

## Decisions
- **Trees:** leafy crowns from cut-out cards near the camera, simple shapes further away.
- **Reflections:** sky and haze only, from the reflection map that `src/sky.rs` already makes. Nearby buildings and trains are not reflected.
- **Limit:** at most **15.5 ms** per frame at 2880 x 1864 on High, in every measured view (13.5 ms was the slowest last time; 60 fps allows 16.7 ms).
- Everything is generated in code. No new dependencies, asset files or map data. MSAA stays.

## Steps
Work on a new branch, `feat/image-quality-2`. One commit per step; `cargo test` and clippy pass after each.

### 0. Plan and baseline
- Copy this plan to `docs/plan-image-quality-2.md`.
- Before changing code, take the pictures and frame times listed under Verification.

### 1. Building materials (new `src/facade.rs`, `src/facade.wesl`; `src/buildings.rs`)
- Add a `FacadeMaterial` = `ExtendedMaterial<StandardMaterial, Facade>`, built like `GroundMaterial` in `src/ground_textures.rs`, including its prepass branch.
- **One detail texture**, with a structure per channel: brick, timber cladding, roof tiles. Each averages 0.5, so the wall colour is kept at a distance. Reuse `tiling_noise`, `pixels` and `centred` from `ground_textures.rs` (make them `pub(crate)`) and `repeating_image` from `src/textures.rs`.
- **Placed by world position:** along the wall and by height for walls, along the slope for roofs. Window tiles vary from 2.2 to 4.5 m in width, so bricks placed by the window coordinates would be stretched.
- **The surface kind goes in the vertex alpha**, which buildings do not use today: render, brick, timber, tiles, flat roof. It is chosen in `building_data`: brick for the red-brown wall colour; mostly timber for low pitched houses; render for the rest; tiles only on pitched roofs. The shader samples outside any branch and mixes by kind.
- One material for all buildings, so the number of draw calls stays the same.
- **Night windows:** `Switched` in `src/lamps.rs` only takes a `StandardMaterial` handle. Let it take either kind, and have `switch` run `apply` on the facade's `base`.

### 2. Window reflections (`src/facade.wesl`, `src/buildings.rs`, `src/train.rs`)
- **Buildings:** store a glass mask in the alpha of the window texture, including its smaller versions. Where it is glass, the shader lowers roughness to about 0.08 and raises reflectance. The mask is averaged with distance, which should limit glitter.
- Tilt the normal of each window very slightly, by a hash of its number, so that a facade does not reflect as one sheet.
- **Trains:** add a `glass` mesh to `VehicleData` for the windscreen and cab side windows, which are part of `dark` today. Give it and the passenger windows a smooth, non-metallic glass material. This covers both trains, as they share `spawn_vehicles`.
- Raise `REFLECTED_SIZE` in `src/sky.rs` from 64 to 128 only if the pictures show a blurry sky. Then keep the source of the blurred levels at its present size, or painting a new sky gets about 16 times slower.

### 3. Trees (new `src/trees.rs`; `src/scenery.rs`, `src/textures.rs`)
- Move `tree_data`, `far_tree_data`, their constants and the spawning out of `scenery.rs`, which is over 1000 lines.
- **Leaf texture with alpha:** needle twigs and leaf clusters in one image. Extend `mip_chain` to carry alpha, and scale the alpha of each smaller version so that the covered share stays the same. Otherwise crowns thin out with distance.
- **Near models:** the three present kinds, each a trunk plus about 40-80 cards. Two or three shapes per kind, picked by hash, with a slightly different shade each.
- **Card light:** normals point out from the middle of the crown, so it is lit as one volume. Use `cull_mode: None` with `double_sided: false`, so that backs keep these normals.
- **Edges:** `AlphaMode::AlphaToCoverage`, which uses the MSAA we have. With MSAA off (Fast), Bevy falls back to a plain cut-off.
- **Three distances:** leafy up to about 150 m, then today's closed models, with `VisibilityRange` fading between them; beyond 700 m from the line, the merged far trees as today. At most about 190 trees stand within 150 m of the points sampled along the line, so the leafy ones stay few.
- Match the average colour of the leafy trees to the closed ones, so the change is not seen.
- Crowns stay within `TREE_SPREAD` (0.36 of the height): `src/lineside.rs` and the camera use it to decide what hides signals and the train.

### 4. Finish
- Tune against the pictures. If the limit is missed, cut in this order: leafy distance (150 to 90 m), cards per tree, shadows from the leafy trees.
- Write the results and what was left out into the plan, update `docs/roadmap.md`, and replace the two pictures in `docs/images`.

## Tests
- Existing mesh, window and tree tests keep passing; the far-tree colour test follows the move.
- New: every detail channel averages 0.5; tiles only on pitched roofs; the leaf texture keeps its covered share at every size; every near model is valid and within `TREE_SPREAD`; facade windows are lit at night and dark by day.

## Verification
1. **Pictures before and after** with `TRAIN_SIM_SHOT`, from the same places:
   - chase 1300 m, cab 3000 m, trackside 2200 m, and orbit
   - 3200 m, the point with the most trees nearby
   - a signal seen from the cab, which must be as easy to read as before
   - chase 1300 m at dusk, at night, in rain and in fog, and once with `TRAIN_SIM_QUALITY=fast`
2. **Frame times** with `TRAIN_SIM_BENCH=1 TRAIN_SIM_SIZE=2880x1864`: chase and cab at 1300, 3000 and 3200 m. Old and new builds in turn, three runs each, with nothing else using the graphics card. Also compare the start-up time it prints.
3. **In motion:** drive Stavanger to Paradis and past 3200 m, looking for shimmering leaves or bricks, and trees that visibly switch. Pictures cannot show this, and the first round left it unchecked. I will ask you to look as well.

## Main risks
- **Shimmer** from leaves and distant bricks. Averaged textures and MSAA should limit it; the drive in step 3 decides.
- **Tree shadows may look too dense:** in the shadow pass Bevy keeps everything above 5% alpha for this kind of edge. If so, the texture gets harder edges.

## Not included
Reflections of surroundings, wind in the trees, balconies and doors, real facade data from the map, grass blades, SSAO and TAA.

## Built: what became different
- **Shadows of leafy trees come from solid stand-ins** (`Leafy::shadow` in `src/trees.rs`), on a layer that only the sun sees. Cutting the leaves out of the shadow maps as well took about 9 ms of a 21 ms frame in the cab at 3200 m. The leafy distance and the number of cards did not have to be cut.
- **More cards than planned:** about 80-110 per tree instead of 40-80. The cards themselves are cheap.
- **Conifers are a lighter green, near and far,** and all trees reflect less. In the sun, the glint on the very dark green looked brown.
- **`REFLECTED_SIZE` stays at 64:** the sky in the windows looks sharp enough.
- **The screenshot tool waits for its picture** before it ends. With several running at once, pictures were lost.
