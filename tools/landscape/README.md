# landscape

Builds the game's Stavanger S – Bryne data set in `assets/stavanger_bryne/` from
OpenStreetMap (via Overpass) and Kartverket's terrain model (DTM, WCS, EPSG:25832).

```sh
uv run python -m landscape build   # fetch (cached in .cache/) and write the assets
uv run pytest                      # unit tests, plus a check that the assets load
```

Answers are cached per query; delete `.cache/` to fetch fresh data. Overpass is often busy; the tool retries with backoff
across mirrors, so a first build can take a quarter of an hour or more. What has been answered is kept if it gives up.

The features are made in two parts, first the stretch to Sandnes and then the rest. The first part so keeps its
houses, roads and trees, in the same order, when the line gets longer.

Output (local frame: origin about the middle of the line, +X east, −Z north, Y = metres
above sea level):

- `track.json`: control points of the open Catmull-Rom line (same sampling as
  `src/track.rs`), stations and platforms by chainage, tunnel/bridge ranges. Chainage starts at the
  Stavanger S buffer stop. `origin` is where the local origin lies from there (x, z), whole
  multiples of 256 m.
  - `second_track` runs from Stavanger to where the double track ends after Skeiane, and there comes to
    lie on ours. From there the line is single; sidings and passing loops are left out.
  - Platforms shorter than 130 m are lengthened, as the train is about 120 m (Ganddal).
- `terrain.bin` / `terrain.json`: 4 m heightmap (`u16` centimetres plus offset), trackbed
  carved in; bridges left uncarved, tunnels opened up as cuttings.
- `features.json`: lakes, buildings (pitched roofs from `roofs.py`), roads and trees.
- `ATTRIBUTION.md`: data credits (ODbL, CC BY 4.0).
