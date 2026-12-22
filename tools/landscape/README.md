# landscape

Builds the game's Stavanger S – Sandnes sentrum data set in `assets/stavanger_sandnes/` from
OpenStreetMap (via Overpass) and Kartverket's terrain model (DTM, WCS, EPSG:25832).

```sh
uv run python -m landscape build   # fetch (cached in .cache/) and write the assets
uv run pytest                      # unit tests, plus a check that the assets load
```

Answers are cached per query; delete `.cache/` to fetch fresh data. Overpass is often busy; the tool retries with backoff
across mirrors, so a first build can take several minutes.

Output (local frame: origin at the Stavanger S buffer stop, +X east, −Z north, Y = metres
above sea level):

- `track.json`: control points of the open Catmull-Rom line (same sampling as
  `src/track.rs`), stations and platforms by chainage, tunnel/bridge ranges.
- `terrain.bin` / `terrain.json`: 4 m heightmap (`u16` centimetres plus offset), trackbed
  carved in; bridges left uncarved, tunnels opened up as cuttings.
- `features.json`: lakes, buildings (pitched roofs from `roofs.py`), roads and trees.
- `ATTRIBUTION.md`: data credits (ODbL, CC BY 4.0).
