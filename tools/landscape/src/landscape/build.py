"""Builds assets/stavanger_bryne/ from OpenStreetMap and Kartverket data."""

import datetime as dt
import json
from pathlib import Path

import numpy as np
from shapely import STRtree
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import substring, unary_union

from . import features, fetch, route
from .geo import Frame, to_utm, to_wgs
from .terrain import Bed, Grid, carve, fill_sea

OUT = Path(__file__).resolve().parents[4] / "assets" / "stavanger_bryne"
RAIL_BBOX = (58.72, 5.62, 58.972, 5.79)  # south, west, north, east
LAST_STATION = "Bryne"
# The local origin from the Stavanger S buffer stop (m): about the middle of the line, for
# precision. Whole squares of 256 m, so that what the game merges by square stays together.
ORIGIN = (-2560.0, 13056.0)
SQUARE = 256.0
# The line was first built to Sandnes. The features on that stretch are still made on their own
# and come first, so that they keep their places and their order. In metres along the line, as
# west, north, east, south from the buffer stop, and as asked for from the map.
FIRST_END = 14856.7
FIRST_BOX = (-2130.6093613187204, -1500.0, 2721.681055590794, 14414.30301768637)
FIRST_BBOX = (58.83633216784603, 5.707699230033327, 58.98116093395646, 5.778419831445645)
CELL = 4.0
MARGIN = 1500.0
NEAR = 600.0  # buildings and roads within this distance of the line
CTRL_STEP = 19.995340112151844  # the step that the line to Sandnes got
SMOOTH = 10  # points of 2 m to each side
BEYOND_END = 350.0
# Between Ganddal and Øksnavadporten the map has two small kinks that the track does not have.
KINKS = (21560.0, 21800.0)
MAX_GRADE = 0.025
PROFILE_WINDOW = 200.0
DIP_WIDTH, DIP_DEPTH = 400.0, 1.5
CARVE_INNER, CARVE_OUTER, BED_DROP = 5.0, 22.0, 0.03
ROAD_GAP = 2.5  # roads end this far from the centre of the second track
TREE_GAP = 5.0  # no trees closer than this to it
TREE_REACH = 3000.0  # nor further from the line, after Sandnes
STRUCTURE_MARGIN = 20.0
MIN_PLATFORM = 130.0  # the train is about 120 m
# Platform 2 at Ganddal serves the passing loop, which is not drawn. Ours stands on the left.
LEFT_OUT = {88147295}
STRIP = 5000.0  # north to south, per question about buildings and roads


def _bbox(b):
    return f"{b[0]},{b[1]},{b[2]},{b[3]}"


def _bbox_around(frame, x0, z0, x1, z1):
    """South, west, north, east of a box in the local frame, which is askew on the map."""
    lon, lat = to_wgs(*frame.to_utm([x0, x0, x1, x1], [z0, z1, z0, z1]))
    return (float(np.floor(lat.min() * 1e4) / 1e4), float(np.floor(lon.min() * 1e4) / 1e4),
            float(np.ceil(lat.max() * 1e4) / 1e4), float(np.ceil(lon.max() * 1e4) / 1e4))


def _map(name, area, *wanted):
    """Asks the map for everything `wanted` in an area (south, west, north, east)."""
    body = "".join(f"{w}({_bbox(area)});" for w in wanted)
    return fetch.overpass(name, f"[out:json][timeout:240];({body});out body geom;")


def _joined(answers):
    """Several answers as one, with what is in more than one of them only once."""
    seen = {(e["type"], e["id"]): e for answer in answers for e in answer["elements"]}
    return {"elements": list(seen.values())}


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
        f'relation["railway"="platform"]({_bbox(RAIL_BBOX)});'
        f'node["railway"~"^(station|halt|buffer_stop)$"]({_bbox(RAIL_BBOX)}););out body geom;',
    )
    rail["elements"] = [e for e in rail["elements"] if e["id"] not in LEFT_OUT]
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

    origin = np.array(ORIGIN)
    frame = Frame(coords[start][0] + ORIGIN[0], coords[start][1] - ORIGIN[1])
    raw = np.array([frame.to_local(*coords[n]) for n, _ in path])
    fine = route.smooth(route.resample(raw, 2.0), SMOOTH)
    ctrl = route.steps(fine, CTRL_STEP)
    s2 = route.chainage(route.catmull_rom_open(ctrl))
    ctrl = route.even_out(ctrl, s2[:: route.SAMPLES_PER_SEGMENT], KINKS)
    dense = route.catmull_rom_open(ctrl)
    s2 = route.chainage(dense)

    # Cut the line a little beyond the last station.
    s_last, _, _ = route.project(dense, s2, frame.to_local(*last))
    keep = s2[:: route.SAMPLES_PER_SEGMENT] <= s_last + BEYOND_END
    beyond = ctrl[int(keep.sum()):]  # only for the slope at the end
    ctrl = ctrl[: int(keep.sum())]

    # Terrain grid around the line, whole squares larger than the one to Sandnes.
    first = np.array(FIRST_BOX) - np.tile(origin, 2)
    more = np.ceil((first[:2] - (ctrl.min(0) - MARGIN)) / SQUARE).clip(0) * SQUARE
    lo = first[:2] - more
    hi = np.maximum(ctrl.max(0) + MARGIN, first[2:])
    cols = int(np.ceil((hi[0] - lo[0]) / CELL))
    rows = int(np.ceil((hi[1] - lo[1]) / CELL))
    e_min = frame.e0 + lo[0]
    n_max = frame.n0 - lo[1]
    n_min = n_max - rows * CELL
    west = int(more[0] / CELL)  # on its own, so that tiles fetched before still fit
    h = fill_sea(np.hstack([
        fetch.dtm(e_min, n_min, west, rows, CELL),
        fetch.dtm(e_min + more[0], n_min, cols - west, rows, CELL)]))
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
    # The other track of the line, on the same bed. It ends where it joins ours.
    second = route.second_path(rail, coords, adj, [n for n, _ in path])
    raw2 = np.array([frame.to_local(*coords[n]) for n, _ in second])
    ctrl2 = route.beside_line(
        route.run_together(raw2, raw, SMOOTH), dense3, s3, CTRL_STEP)
    dense_second = route.catmull_rom_open(ctrl2)
    s_second = route.chainage(dense_second)
    second_xz = dense_second[:, [0, 2]]

    def on_second(s):
        """Chainage on the second track beside `s` on ours."""
        at = [np.interp(s, s3, dense_xz[:, k]) for k in (0, 1)]
        return route.project(second_xz, s_second, at)[0]

    second_end = route.project(dense_xz, s3, second_xz[-1])[0]
    beside = [(st["kind"], on_second(st["s0"]), on_second(min(st["s1"], second_end)))
              for st in structures if st["s0"] < second_end]
    second_bridges = [(a, b) for kind, a, b in beside if kind == "bridge"]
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

    platforms = [route.lengthen(p, MIN_PLATFORM, bridges) for p in route.dedupe_platforms(platforms)]

    # Map features, first to Sandnes and then the rest.
    line = LineString(dense_xz)
    everything = box(lo[0], lo[1], hi[0], hi[1])
    area = _bbox_around(frame, *everything.bounds)
    water_osm = _map("water", area, 'way["natural"="water"]', 'relation["natural"="water"]')
    lakes = features.water(water_osm, frame, to_utm, grid, everything)

    first_line = LineString(dense_xz[s3 <= FIRST_END])
    first_near, first_clip = first_line.buffer(NEAR), box(*first)
    near = line.buffer(NEAR).difference(first_near)
    strips = [_bbox_around(frame, *near.intersection(box(lo[0], z, hi[0], z + STRIP)).bounds)
              for z in np.arange(near.bounds[1], near.bounds[3], STRIP)]
    second_line = LineString(second_xz)
    old_end = on_second(FIRST_END)
    ours_there = [features.platform_polygon(dense_xz, s3, p) for p in platforms]
    theirs = [features.platform_polygon(second_xz, s_second, p) for p in other_platforms]
    first_platforms = [poly for poly, p in zip(ours_there, platforms) if p["s0"] < FIRST_END]
    first_platforms += [poly for poly, p in zip(theirs, other_platforms) if p["s0"] < old_end]
    raw_houses, streets, forests = [], [], []
    for part, beside_part, around, clip, done, near_areas, green_area in (
        (first_line, LineString(second_xz[s_second <= old_end]), first_near, first_clip, None,
         [FIRST_BBOX], FIRST_BBOX),
        (line, second_line, near,
         everything.intersection(line.buffer(TREE_REACH)).difference(first_clip), first_near,
         strips, area),
    ):
        building_osm = _joined([
            _map("buildings", a, 'way["building"]', 'relation["building"]') for a in near_areas])
        road_osm = _joined([_map("roads", a, 'way["highway"]') for a in near_areas])
        green_osm = _map(
            "green", green_area, 'way["natural"="wood"]', 'relation["natural"="wood"]',
            'way["landuse"~"^(forest|grass|meadow|village_green)$"]', 'relation["landuse"="forest"]',
            'way["leisure"="park"]', 'relation["leisure"="park"]')
        raw_houses.append(features.buildings(building_osm, frame, to_utm, grid, around, done))
        streets += features.roads(road_osm, frame, to_utm, around)
        blockers = [part.buffer(8.0)] + [
            Polygon(b["rings"][0]).buffer(1.0) for houses in raw_houses for b in houses]
        blockers += features.road_blockers(streets)
        # Clear of the second track only here, so that every other tree stays where it is.
        forests.append(features.clear_trees(
            features.trees(green_osm, frame, to_utm, grid, clip, blockers), beside_part, TREE_GAP))
    # Trees of the first part where something of the second one stands now.
    taken = STRtree(blockers)
    free = lambda t: not len(taken.query(Point(t[0], t[1]), predicate="intersects"))
    old = forests[0]
    forest = features.in_place(
        [[t] for t in old],
        [features.clear_trees([t] if free(t) else [], second_line, TREE_GAP) for t in old],
        forests[1])

    # Also after the trees, for the same reason as the streets below.
    first_houses, rest = raw_houses
    houses = features.in_place(
        [features.clear_platforms([b], first_platforms) for b in first_houses],
        [features.clear_platforms([b], ours_there + theirs) for b in first_houses],
        features.clear_platforms(rest, ours_there + theirs))

    # Streets that run above an opened-up tunnel would hang down the cutting walls.
    # (After the trees, so that these stay the same and keep clear of the old streets.)
    cuts = []
    ours = [(st["kind"], st["s0"], st["s1"]) for st in structures]
    for whole, length, stretches in ((line, s3[-1], ours), (second_line, s_second[-1], beside)):
        for kind, a, b in stretches:
            if kind == "tunnel":
                flat = whole.length / float(length)
                part = substring(whole, a * flat, b * flat)
                cuts.append(part.buffer(CARVE_OUTER, cap_style="flat"))
    # Streets also end at the second track, and at ours after Sandnes, but go on under bridges.
    flat = line.length / float(s3[-1])
    under = unary_union(
        [substring(second_line, a, b).buffer(2 * ROAD_GAP) for a, b in second_bridges]
        + [substring(line, a * flat, b * flat).buffer(2 * ROAD_GAP) for a, b in bridges
           if a > FIRST_END])
    for track in (second_line, substring(line, FIRST_END * flat, line.length)):
        cuts.append(track.buffer(ROAD_GAP).difference(under))
    streets = features.clip_roads(streets, unary_union(cuts))

    # Write.
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "track.json").write_text(json.dumps({
        "origin": list(ORIGIN),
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
