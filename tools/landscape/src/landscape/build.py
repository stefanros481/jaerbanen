"""Builds assets/stavanger_sandnes/ from OpenStreetMap and Kartverket data."""

import datetime as dt
import json
from pathlib import Path

import numpy as np
from shapely.geometry import LineString, Polygon, box
from shapely.ops import substring, unary_union

from . import features, fetch, route
from .geo import Frame, to_utm, to_wgs
from .terrain import Bed, Grid, carve, fill_sea

OUT = Path(__file__).resolve().parents[4] / "assets" / "stavanger_sandnes"
RAIL_BBOX = (58.825, 5.690, 58.972, 5.790)  # south, west, north, east
LAST_STATION = "Sandnes sentrum"
CELL = 4.0
MARGIN = 1500.0
NEAR = 600.0  # buildings and roads within this distance of the line
CTRL_STEP = 20.0
BEYOND_END = 250.0
MAX_GRADE = 0.025
PROFILE_WINDOW = 200.0
DIP_WIDTH, DIP_DEPTH = 400.0, 1.5
CARVE_INNER, CARVE_OUTER, BED_DROP = 5.0, 22.0, 0.03
ROAD_GAP = 2.5  # roads end this far from the centre of the second track
TREE_GAP = 5.0  # no trees closer than this to it
STRUCTURE_MARGIN = 20.0


def _bbox(b):
    return f"{b[0]},{b[1]},{b[2]},{b[3]}"


def _merge(ranges):
    out = []
    for a, b in sorted(ranges):
        if out and a <= out[-1][1]:
            out[-1][1] = max(out[-1][1], b)
        else:
            out.append([a, b])
    return out


def build() -> None:
    rail = fetch.overpass(
        "rail",
        f'[out:json][timeout:120];(way["railway"~"^(rail|platform)$"]({_bbox(RAIL_BBOX)});'
        f'node["railway"~"^(station|halt|buffer_stop)$"]({_bbox(RAIL_BBOX)}););out body geom;',
    )
    coords, adj = route.rail_graph(rail, to_utm)
    nodes = [e for e in rail["elements"] if e["type"] == "node"]
    stations = [(e["tags"]["name"], to_utm(e["lon"], e["lat"])) for e in nodes
                if e["tags"].get("railway") in ("station", "halt") and "name" in e["tags"]]
    stavanger = next(p for n, p in stations if n.startswith("Stavanger"))
    buffers = [to_utm(e["lon"], e["lat"]) for e in nodes if e["tags"].get("railway") == "buffer_stop"]
    buffer_pt = min(buffers, key=lambda p: (p[0] - stavanger[0]) ** 2 + (p[1] - stavanger[1]) ** 2)
    start = route.nearest_node(coords, *buffer_pt)
    # Any main-line node well south of the last station will do (either of the two tracks).
    last = next(p for n, p in stations if n == LAST_STATION)
    goal = {k for k, (_, n) in coords.items() if n < last[1] - 2 * BEYOND_END}
    path = route.shortest_path(adj, start, goal, coords)

    frame = Frame(*coords[start])
    raw = np.array([frame.to_local(*coords[n]) for n, _ in path])
    fine = route.smooth(route.resample(raw, 2.0), 10)
    ctrl = route.resample(fine, CTRL_STEP)
    dense = route.catmull_rom_open(ctrl)
    s2 = route.chainage(dense)

    # Cut the line a little beyond the last station.
    s_last, _, _ = route.project(dense, s2, frame.to_local(*last))
    keep = s2[:: route.SAMPLES_PER_SEGMENT] <= s_last + BEYOND_END
    beyond = ctrl[int(keep.sum()):]  # only for the slope at the end
    ctrl = ctrl[: int(keep.sum())]

    # Terrain grid around the line.
    lo = ctrl.min(0) - MARGIN
    hi = ctrl.max(0) + MARGIN
    cols = int(np.ceil((hi[0] - lo[0]) / CELL))
    rows = int(np.ceil((hi[1] - lo[1]) / CELL))
    e_min = frame.e0 + lo[0]
    n_max = frame.n0 - lo[1]
    n_min = n_max - rows * CELL
    h = fill_sea(fetch.dtm(e_min, n_min, cols, rows, CELL))
    grid = Grid(h, lo[0] + CELL / 2, lo[1] + CELL / 2, CELL)

    # Structures (bridges, tunnels) and speed limits as chainage ranges on the smoothed line.
    dense = route.catmull_rom_open(ctrl)
    s2 = route.chainage(dense)
    ranges = []
    edge_kmh = route.edge_speeds(rail)
    limit_edges = []
    for (a, _), (b, kind) in zip(path, path[1:]):
        sa, _, _ = route.project(dense, s2, frame.to_local(*coords[a]))
        sb, _, _ = route.project(dense, s2, frame.to_local(*coords[b]))
        limit_edges.append((sa, sb, edge_kmh.get((a, b))))
        if kind:
            ranges.append((kind, min(sa, sb), max(sa, sb)))
    structures = []
    for kind in ("tunnel", "bridge"):
        for a, b in _merge([(a, b) for k, a, b in ranges if k == kind]):
            if b - a > 1:
                structures.append({"kind": kind, "s0": round(a, 1), "s1": round(b, 1)})

    # Vertical profile at the control points.
    cs = s2[:: route.SAMPLES_PER_SEGMENT]
    mask = np.zeros(len(ctrl), bool)
    for st in structures:
        mask |= (cs >= st["s0"] - STRUCTURE_MARGIN) & (cs <= st["s1"] + STRUCTURE_MARGIN)
    longer = np.concatenate([ctrl, beyond])
    cs = np.concatenate([cs, cs[-1] + route.chainage(np.concatenate([ctrl[-1:], beyond]))[1:]])
    mask = np.concatenate([mask, np.zeros(len(beyond), bool)])
    ground = grid.sample(longer[:, 0], longer[:, 1])
    ground = np.interp(cs, cs[~mask], ground[~mask])
    mask |= route.dips(cs, ground, DIP_WIDTH, DIP_DEPTH)
    y = route.profile(cs, ground, mask, PROFILE_WINDOW, MAX_GRADE)[: len(ctrl)]
    ctrl3 = np.stack([ctrl[:, 0], y, ctrl[:, 1]], axis=1)
    dense3 = route.catmull_rom_open(ctrl3)
    s3 = route.chainage(dense3)
    dense_xz = dense3[:, [0, 2]]
    scale = s3[-1] / s2[-1]
    for st in structures:
        st["s0"], st["s1"] = round(st["s0"] * scale, 1), round(st["s1"] * scale, 1)

    limits = route.speed_limits(
        [(a * scale, b * scale, kmh) for a, b, kmh in limit_edges], float(s3[-1]))

    # Bridges keep the ground below them. Tunnels are opened up as cuttings: the one at
    # Stavanger S would otherwise hide the train at the start (user decision).
    bridges = [(st["s0"], st["s1"]) for st in structures if st["kind"] == "bridge"]
    # The other track of the line, on the same bed.
    second = route.second_path(rail, coords, adj, {n for n, _ in path}, goal)
    raw2 = np.array([frame.to_local(*coords[n]) for n, _ in second])
    ctrl2 = route.beside_line(
        route.smooth(route.resample(raw2, 2.0), 10), dense3, s3, CTRL_STEP)
    dense_second = route.catmull_rom_open(ctrl2)
    s_second = route.chainage(dense_second)
    second_xz = dense_second[:, [0, 2]]

    def on_second(s):
        """Chainage on the second track beside `s` on ours."""
        at = [np.interp(s, s3, dense_xz[:, k]) for k in (0, 1)]
        return route.project(second_xz, s_second, at)[0]

    second_bridges = [(on_second(a), on_second(b)) for a, b in bridges]
    grid = carve(grid, [
        Bed(dense_xz, s3, dense3[:, 1], bridges),
        Bed(second_xz, s_second, dense_second[:, 1], second_bridges),
    ], CARVE_INNER, CARVE_OUTER, BED_DROP)

    station_list = []
    for name, p in stations:
        s, d, _ = route.project(dense_xz, s3, frame.to_local(*p))
        if d < 60 and 0 <= s <= s3[-1]:
            station_list.append({"name": name, "s": round(s, 1)})
    station_list.sort(key=lambda st: st["s"])

    platforms, other_platforms = [], []
    for tags, poly in features.polygons(rail, frame, to_utm, lambda t: t.get("railway") == "platform"):
        pts = np.asarray(poly.exterior.coords)
        p = route.platform_beside(pts, dense_xz, s3)
        if p and not route.beyond(p, dense_xz, s3, second_xz, s_second):
            platforms.append(p)
        elif (p := route.platform_beside(pts, second_xz, s_second)):
            other_platforms.append(p)  # chainage along the second track; no stop of ours

    platforms = route.dedupe_platforms(platforms)

    # Map features.
    clip = box(lo[0], lo[1], hi[0], hi[1])
    line = LineString(dense_xz)
    near = line.buffer(NEAR)
    w, s_ = to_wgs(e_min, n_min)
    e_, n_ = to_wgs(e_min + cols * CELL, n_max)
    fb = _bbox((s_, w, n_, e_))
    q = lambda body: f"[out:json][timeout:240];({body});out body geom;"
    water_osm = fetch.overpass("water", q(f'way["natural"="water"]({fb});relation["natural"="water"]({fb});'))
    building_osm = fetch.overpass("buildings", q(f'way["building"]({fb});relation["building"]({fb});'))
    road_osm = fetch.overpass("roads", q(f'way["highway"]({fb});'))
    green_osm = fetch.overpass("green", q(
        f'way["natural"="wood"]({fb});relation["natural"="wood"]({fb});'
        f'way["landuse"~"^(forest|grass|meadow|village_green)$"]({fb});'
        f'relation["landuse"="forest"]({fb});way["leisure"="park"]({fb});relation["leisure"="park"]({fb});'
    ))
    lakes = features.water(water_osm, frame, to_utm, grid, clip)
    houses = features.buildings(building_osm, frame, to_utm, grid, near)
    streets = features.roads(road_osm, frame, to_utm, near)
    blockers = [line.buffer(8.0)] + [Polygon(b["rings"][0]).buffer(1.0) for b in houses]
    blockers += features.road_blockers(streets)
    forest = features.trees(green_osm, frame, to_utm, grid, clip, blockers)

    # Also after the trees, for the same reason as the streets below.
    houses = features.clear_platforms(
        houses, [features.platform_polygon(dense_xz, s3, p) for p in platforms]
        + [features.platform_polygon(second_xz, s_second, p) for p in other_platforms])

    # Streets that run above an opened-up tunnel would hang down the cutting walls.
    # (After the trees, so that these stay the same and keep clear of the old streets.)
    second_line = LineString(second_xz)
    cuts = []
    for st in structures:
        if st["kind"] == "tunnel":
            for whole, a, b, length in (
                (line, st["s0"], st["s1"], s3[-1]),
                (second_line, on_second(st["s0"]), on_second(st["s1"]), s_second[-1]),
            ):
                flat = whole.length / float(length)
                part = substring(whole, a * flat, b * flat)
                cuts.append(part.buffer(CARVE_OUTER, cap_style="flat"))
    # Streets also end at the second track, but go on under its bridges.
    under = unary_union([
        substring(second_line, a, b).buffer(2 * ROAD_GAP) for a, b in second_bridges])
    cuts.append(second_line.buffer(ROAD_GAP).difference(under))
    streets = features.clip_roads(streets, unary_union(cuts))

    # Last of all, so that every other tree stays where it is.
    forest = features.clear_trees(forest, second_line, TREE_GAP)

    # Write.
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "track.json").write_text(json.dumps({
        "points": np.round(ctrl3, 3).tolist(),
        "second_track": np.round(ctrl2, 3).tolist(),
        "length": round(float(s3[-1]), 2),
        "stations": station_list,
        "platforms": platforms,
        "other_platforms": other_platforms,
        "structures": structures,
        "speed_limits": limits,
    }, separators=(",", ":")))
    offset = float(np.floor(grid.h.min()))
    cm = np.round((grid.h - offset) * 100).clip(0, 65535).astype("<u2")
    (OUT / "terrain.bin").write_bytes(cm.tobytes())
    (OUT / "terrain.json").write_text(json.dumps({
        "cols": cols, "rows": rows, "cell": CELL,
        "x0": round(float(grid.x0), 3), "z0": round(float(grid.z0), 3),
        "offset": offset, "scale": 0.01,
    }, indent=2))
    (OUT / "features.json").write_text(json.dumps({
        "water": lakes, "buildings": houses, "roads": streets, "trees": forest,
    }, separators=(",", ":")))
    (OUT / "ATTRIBUTION.md").write_text(
        "# Data sources\n\n"
        "- Railway, stations, platforms, water, buildings, roads and green areas: "
        "© OpenStreetMap contributors, available under the Open Database License (ODbL), "
        "https://www.openstreetmap.org/copyright\n"
        "- Terrain: digital terrain model (DTM) © Kartverket, CC BY 4.0, https://hoydedata.no\n\n"
        f"Fetched and processed on {dt.date.today().isoformat()} by `tools/landscape`.\n"
    )

    print(f"route {s3[-1]:.0f} m, {len(ctrl3)} control points, "
          f"height {y.min():.1f}..{y.max():.1f} m")
    print("stations:", ", ".join(f"{st['name']} @ {st['s']:.0f} m" for st in station_list))
    print(f"platforms {len(platforms)} + {len(other_platforms)}, structures {structures}")
    print(f"terrain {cols}x{rows} cells, {h.min():.1f}..{h.max():.1f} m")
    print(f"lakes {len(lakes)}, buildings {len(houses)}, roads {len(streets)}, trees {len(forest)}")
