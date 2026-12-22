# Plan: Real landscape, Stavanger S to Mariero

## Context
The train currently drives a flat, invented 3.6 km oval (`Track::demo_loop`) on a 3.2 km green plane. Goal: replace it with the real line from Stavanger S to Mariero (part of Jærbanen), on real terrain with its surroundings.

User choices:
- **Real map data**: OpenStreetMap for the line, water, roads, buildings, stations and green areas, and Kartverket elevation for the terrain. An offline tool turns these into compact files in `assets/`, and the game loads them. Credit required: OSM (ODbL) and Kartverket (CC BY 4.0).
- **Open line with buffer stops** at both ends, and the reverser to drive back.
- **First version includes** terrain and water, stations and platforms, buildings, and roads and trees.
- **One drivable track** along the real alignment. A second, visual-only track is deferred.

## Branching / housekeeping
- New branch `feat/stavanger-landscape` from `main` (never develop on `main`).
- First action: copy this plan to `docs/plan-stavanger-landscape.md` (plans live in `/docs`).
- Before coding, check the Kartverket elevation download endpoint (WCS for the national DTM, 1 m). If it can't be scripted, fall back to a manual GeoTIFF export from hoydedata.no that the tool reads. Look up current docs with Context7/Ref for: Overpass QL, `pyproj`, `rasterio`, `mapbox-earcut`, `serde_json`, and Bevy 0.20.1 `DistanceFog` (`bevy_pbr-0.20.1/src/fog.rs`).

## Part 1: Offline data tool (`tools/landscape/`, Python managed with uv)
`uv init` project with `pyproject.toml`. Dependencies: `httpx`, `pyproj`, `numpy`, `shapely`, `rasterio`, `mapbox-earcut`, plus `pytest` as a dev dependency. Run it with `uv run python -m landscape build` (fetches the data, writes `assets/stavanger_mariero/`, and caches raw downloads in `tools/landscape/.cache/`, which is gitignored).

Steps:
1. **Line**:
   - Use Overpass to fetch `railway=rail` ways in a bbox around the two stations.
   - Build a graph and take the shortest path from the end of the Stavanger S terminus track to past the Mariero platform, skipping `service=*` (sidings and yard tracks).
   - Project to EPSG:25832 (UTM 32N). The local frame has its origin at the Stavanger S buffer stop: +X is east, −Z is north, Y is up, all in metres.
   - Smooth the path (Douglas-Peucker at about 1 m, then a moving-average fit) and emit control points about every 20 m.
2. **Vertical profile**:
   - Sample the DTM along the line, low-pass it over about 200 m, and cap the gradient at 2.5 %. This gives a Y for each control point.
   - On `bridge=yes` / `tunnel=yes` sections, interpolate the profile linearly instead of following the ground.
3. **Terrain**:
   - Crop the DTM to the line's bbox plus 1.5 km, resampled to a 4 m grid.
   - Carve the trackbed: within 4 m of the centreline set the height to the track profile minus the ballast depth, and blend back to the natural ground by 20 m (cuttings and embankments). Skip bridges.
   - Write `terrain.bin` (raw little-endian `u16`, in centimetres, with an offset) and `terrain.json` (width, height, cell size, origin, offset).
4. **Features** (`features.json`, all in local metres):
   - `water`: lakes (`natural=water`) as triangulated polygons, each with a surface height (the median DTM at its rim). The sea is a single plane at Y = 0, and terrain cells at or below sea level are pushed to −3 m.
   - `buildings`: footprints within 500 m of the line, triangulated roof, base height = minimum DTM under the footprint. Height comes from the `height` tag, else `building:levels × 3 m`, else 9 m.
   - `roads`: `highway=*` polylines with a width per class (motorway 14 m … footway 2 m). Bridges are skipped for now.
   - `trees`: seeded random points inside `natural=wood`, `landuse=forest|grass|park` and `leisure=park`, at a density per class, capped at 25 000 total, each with a height.
   - `stations`: `railway=station|halt` nodes within 60 m of the line, projected to a chainage `s` (Stavanger S and Mariero, plus any intermediate stations OSM has). `platforms`: `railway=platform` ways near the line, converted to an `s` range and a side (left or right).
5. Write `track.json` (control points, total length, buffer-stop chainages) and `ATTRIBUTION.md` (OSM ODbL, Kartverket CC BY 4.0, and the fetch date).

Commit the generated `assets/stavanger_mariero/` (a few MB), so the game never needs the network. Pytest covers: the projection round trip, gradient cap, smoothing (no point moves more than 3 m), the carving blend, and that the output files load.

## Part 2: Game changes (Rust)
Add the `serde` (with the derive feature) and `serde_json` crates via `cargo add`. Data is loaded synchronously at startup with `std::fs` from `concat!(env!("CARGO_MANIFEST_DIR"), "/assets/...")`.

- **`src/track.rs`**: add an open line next to the existing closed loop.
  - `Track { closed: bool, .. }`, with a new constructor `Track::open_line(&[Vec3])` that mirrors the end control points as phantom endpoints.
  - On an open line, `wrap` clamps to `[0, L]`, and `signed_distance` is simply `to − from`.
  - Keep `closed_loop` and `demo_loop` unchanged, so the existing tests still pass.
  - Add `Track::from_route_file(path)`.
- **`src/track_mesh.rs`**:
  - On an open line, `ring_layout` and `extrude` run from 0 to L without the wrap-around ring, and sleepers are spaced the same way.
  - Add a buffer-stop mesh (beams with a red/white face) at each end, using `MeshData::push_beam` / `push_oriented_box` (`src/mesh_data.rs`).
  - `extrude` already uses `track.position(s)` in 3D, so gradients just work. Sleepers should use the tangent with pitch (they already do).
- **`src/train.rs` (`drive_train`)**:
  - On an open line, clamp `head_s` to `[train_length() + 2, L − 2]`.
  - When it hits an end, set `speed = 0` and record a `BufferStop` hit for the HUD.
  - The start position is at Stavanger S: the tail is 10 m from the buffer stop and the train faces Mariero.
- **`src/physics.rs` (`upcoming_min_radius`)**: clamp the samples to the line (`wrap` handles it).
- **`src/camera.rs`**:
  - The trackside station already goes through `wrap` / `signed_distance`. On an open line, clamp it inside `[30, L − 30]`.
  - Clamp the camera eye to at least `terrain.height_at(x, z) + 1.5` in every view, so it never drops below ground in cuttings.
- **new `src/terrain.rs`**:
  - A `Terrain` resource (heightmap plus `height_at(x, z)` with bilinear sampling).
  - The mesh is built in 256 m chunks at 4 m resolution, one `Mesh3d` per chunk so frustum culling works.
  - Vertex colours come from slope and height: grass, rock on steep ground, sand/darker near the sea.
- **new `src/scenery.rs`**: builds and spawns the feature meshes.
  - **Water**: lake meshes, plus the sea plane with a low-roughness blue material.
  - **Buildings**: walls and roofs merged per chunk, with colour varied per building by hash (reuse the hash from `track_mesh::ballast_texture`, moved to `mesh_data.rs`).
  - **Roads**: ribbons draped on the terrain, sampled every 5 m and raised 5 cm.
  - **Platforms**: concrete slabs 0.55 m above rail height, beside the track over their `s` range, each with a simple shelter.
  - **Station name boards**: a blank board mesh on each platform; the station name itself is shown in the HUD (no 3D text in this version).
  - **Trees**: three procedural tree meshes (cylinder trunk plus cone or sphere canopy, via `push_cylinder` / `push_prism`), spawned as entities that share mesh and material handles so Bevy batches them.
- **`src/main.rs`**:
  - Load the route, terrain and features, replacing `demo_loop` and the 3200 m plane.
  - Set the camera far plane to 8000 and add `DistanceFog` (pale blue-grey haze, starting at about 1.5 km) to hide the terrain edge.
  - Turn the sun to a westerly afternoon angle.
- **`src/hud.rs`**:
  - Show the next station and its distance (`Next: Mariero 1.2 km`), from `stations` and the direction of travel.
  - Add a `BUFFER STOP` warning.
  - Show a small attribution line ("© OpenStreetMap contributors, © Kartverket").

## Verification
- `uv run pytest` in `tools/landscape/`, then `uv run python -m landscape build`. It should produce the files and print the route length and stations. Sanity checks: the route is 3–6 km, and the first and last stations are Stavanger and Mariero.
- `cargo test`. New tests:
  - Open-line clamping and `signed_distance`.
  - `drive_train` stops at both buffer stops.
  - The route loads, with every curve radius ≥ 150 m except within 300 m of Stavanger S, and gradient ≤ 2.5 %.
  - `terrain.height_at` along the line is within 0.5 m of the track bed.
  - All scenery meshes pass `mesh_data::test_util::assert_valid`.
  - Existing loop tests still pass.
- `cargo run --release`, then check by hand:
  - The run starts at Stavanger S beside the lake and the town centre.
  - Drive to Mariero in every camera view. The terrain and buildings should look right, the camera should never go underground, platforms should appear at the stations, and the next station should count down in the HUD.
  - The buffer stop at Mariero halts the train, and the reverser takes it back.
  - Aim for 60 fps or better on the M4.
- Compare a top-down orbit view with a map of the area for the alignment.

## Implementation notes (deviations from the plan)
- The OSM rail graph needs a **direction-aware** shortest path (no reversing at switches); plain Dijkstra U-turned onto a connecting track near Stavanger S. The goal is any main-line node well south of Mariero.
- OSM tags ~200 m south of the Stavanger S buffer stops as `tunnel=yes`, with ground ~9 m above the rails. **User decision: open it up**; only bridges stay uncarved.
- Overlapping same-side platforms (island platforms of neighbouring tracks at Stavanger S) are de-duplicated, keeping the one nearest the track.
- Station and platform data live in `track.json` (chainage based) rather than `features.json`.
- The ground clamp applies to chase, trackside and orbit, not the cab.
- The trackside camera picks the side with a clear view of the train, using a 2 m raster of roof heights (`scenery::Skyline`). If both sides are blocked, it rises above the roofs.
- Dev aid `src/devshot.rs`: `TRAIN_SIM_SHOT=out.png [TRAIN_SIM_HEAD_S=..] [TRAIN_SIM_VIEW=..]` renders one frame to a PNG and exits.
- Streets above the opened-up tunnel are clipped out of the cutting (`features.clip_roads`); draped, they hung down its walls.
- `Terrain::height_at` samples the drawn triangles, not a bilinear surface, and road ribbons are subdivided across their width, so terrain no longer pokes through roads.
