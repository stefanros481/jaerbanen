"""OSM features (water, buildings, roads, green areas, platforms) in the local frame."""

import re

import mapbox_earcut as earcut
import numpy as np
from shapely import STRtree
from shapely.geometry import LineString, MultiPolygon, Point, Polygon
from shapely.ops import linemerge, polygonize

from . import roofs

ROAD_WIDTHS = {
    "motorway": 14.0, "trunk": 12.0, "primary": 10.0, "secondary": 9.0, "tertiary": 8.0,
    "motorway_link": 7.0, "trunk_link": 7.0, "primary_link": 7.0, "secondary_link": 6.0,
    "tertiary_link": 6.0, "unclassified": 6.0, "residential": 6.0, "living_street": 5.0,
    "service": 4.0, "pedestrian": 5.0, "cycleway": 2.5, "footway": 2.0, "path": 1.5,
}
# Trees per square metre, and the tree kinds (0 conifer, 1 broadleaf, 2 round) to draw from.
GREEN_DENSITY = {
    "wood": (1 / 60, (0, 0, 1, 2)),
    "forest": (1 / 60, (0, 0, 0, 1)),
    "park": (1 / 250, (1, 2, 2)),
    "grass": (1 / 1500, (1, 2)),
}
TREE_SHARE = 0.50342  # of these, how many to keep
# Buildings without windows, apart from garages, sheds and barns.
WINDOWLESS = roofs.LOW_KINDS | {
    "roof", "stairwell", "service", "transformer", "transformer_kiosk", "transformer_bay",
    "transformer_tower", "silo", "storage_tank", "bunker", "greenhouse", "container",
}


def _xz(frame, to_utm, geometry):
    lon = np.array([g["lon"] for g in geometry])
    lat = np.array([g["lat"] for g in geometry])
    x, z = frame.to_local(*to_utm(lon, lat))
    return np.stack([x, z], axis=1)


def polygons(osm: dict, frame, to_utm, want) -> list[tuple[dict, Polygon]]:
    """Closed ways and multipolygon relations whose tags satisfy `want(tags)`."""
    out = []
    for el in osm["elements"]:
        tags = el.get("tags", {})
        if not want(tags):
            continue
        if el["type"] == "way" and len(el.get("geometry", [])) >= 4 and el["nodes"][0] == el["nodes"][-1]:
            poly = Polygon(_xz(frame, to_utm, el["geometry"]))
            if poly.is_valid and poly.area > 1:
                out.append((tags, poly))
        elif el["type"] == "relation" and tags.get("type") == "multipolygon":
            outer, inner = [], []
            for m in el.get("members", []):
                if m["type"] != "way" or "geometry" not in m:
                    continue
                line = LineString(_xz(frame, to_utm, m["geometry"]))
                (inner if m.get("role") == "inner" else outer).append(line)
            shells = list(polygonize(linemerge(outer))) if outer else []
            holes = list(polygonize(linemerge(inner))) if inner else []
            for shell in shells:
                poly = shell
                for hole in holes:
                    if shell.contains(hole):
                        poly = poly.difference(hole)
                for p in poly.geoms if isinstance(poly, MultiPolygon) else [poly]:
                    if p.is_valid and p.area > 1:
                        out.append((tags, p))
    return out


def triangulate(poly: Polygon) -> tuple[np.ndarray, np.ndarray]:
    """Vertices (N, 2) and triangle indices of a polygon with holes (rings unclosed)."""
    rings = [np.asarray(poly.exterior.coords)[:-1]] + [
        np.asarray(r.coords)[:-1] for r in poly.interiors
    ]
    verts = np.concatenate(rings)
    ends = np.cumsum([len(r) for r in rings]).astype(np.uint32)
    idx = earcut.triangulate_float64(verts, ends)
    return verts, idx


def _round(a, nd=2):
    return np.round(np.asarray(a, dtype=float), nd).tolist()


def water(osm, frame, to_utm, grid, clip: Polygon) -> list[dict]:
    """Lakes as triangulated polygons, each with a surface height from the DTM at its rim."""
    out = []
    for tags, poly in polygons(osm, frame, to_utm, lambda t: t.get("natural") == "water"):
        if tags.get("water") in ("river", "canal") or not poly.intersects(clip):
            continue
        poly = poly.intersection(clip)
        for p in poly.geoms if hasattr(poly, "geoms") else [poly]:
            if not isinstance(p, Polygon) or p.area < 50:
                continue
            rim = np.asarray(p.exterior.coords)
            level = float(np.nanmedian(grid.sample(rim[:, 0], rim[:, 1])))
            if level <= 0.2:
                continue  # sea inlets: covered by the sea plane
            verts, idx = triangulate(p)
            out.append({"name": tags.get("name"), "y": round(level, 2),
                        "vertices": _round(verts), "indices": idx.tolist()})
    return out


def _height(tags) -> float:
    for key in ("height", "building:height"):
        m = re.match(r"\s*([0-9.]+)", tags.get(key, ""))
        if m:
            return max(2.5, float(m.group(1)))
    m = re.match(r"\s*([0-9.]+)", tags.get("building:levels", ""))
    if m:
        return max(1.0, float(m.group(1))) * 3.0 + 1.0
    # The map gives almost no garage or shed a height; those have one storey.
    kind = tags.get("building")
    if kind in ("barn", "boathouse"):
        return 6.0
    return 4.0 if kind in WINDOWLESS else 9.0


def _building(poly: Polygon, base: float, height: float, kind: str, slope: float | None) -> dict:
    """`slope` is the rise per metre of a pitched roof, None for a flat one."""
    roof = roofs.pitched(poly, height, slope) if slope else None
    return {
        "rings": [_round(np.asarray(r.coords)[:-1]) for r in [poly.exterior, *poly.interiors]],
        "base": base,
        "height": height,
    } | (roof or {"roof": triangulate(poly)[1].tolist()}) | (
        {"windowless": True} if kind in WINDOWLESS else {})


def platform_polygon(line_xz, s, p: dict) -> Polygon:
    """Footprint of a platform given by its chainage range, side and lateral extent."""
    k = (s >= p["s0"]) & (s <= p["s1"])
    pts = line_xz[k]
    t = np.gradient(pts, axis=0)
    t /= np.linalg.norm(t, axis=1)[:, None]
    out = np.stack([-t[:, 1], t[:, 0]], axis=1) * p["side"]
    return Polygon(np.vstack([pts + out * p["inner"], (pts + out * p["outer"])[::-1]]))


def clear_platforms(building_list: list[dict], platforms: list[Polygon], min_area=20.0) -> list[dict]:
    """Keeps platforms free: buildings are drawn as solid blocks, so platform roofs
    (and stairwells, which lie inside a station building) are left out, and station buildings are cut back to the platform's rear edge. Drops the `kind` and `slope` keys."""
    out = []
    for b in building_list:
        b = dict(b)
        kind, slope = b.pop("kind"), b.pop("slope", None)
        poly = Polygon(b["rings"][0], b["rings"][1:])
        blocking = [p for p in platforms if p.intersection(poly).area > 1.0]
        if not blocking:
            out.append(b)
            continue
        if kind in ("roof", "stairwell"):
            continue
        for p in blocking:
            poly = poly.difference(p.buffer(0.3))
        # The platform edge has a corner every few metres, too short for walls with windows.
        poly = poly.simplify(0.05)
        for part in poly.geoms if hasattr(poly, "geoms") else [poly]:
            if isinstance(part, Polygon) and part.area >= min_area:
                out.append(_building(part, b["base"], b["height"], kind, slope))
    return out


def buildings(osm, frame, to_utm, grid, near: Polygon, done: Polygon | None = None) -> list[dict]:
    """The buildings that reach into `near`, but not those that reach into `done`."""
    out = []
    for tags, poly in polygons(osm, frame, to_utm, lambda t: "building" in t and t.get("building") != "no"):
        if not poly.intersects(near) or poly.area < 6:
            continue
        if done is not None and poly.intersects(done):
            continue
        poly = poly.simplify(0.2)
        if not isinstance(poly, Polygon) or not poly.is_valid:
            continue
        poly = poly.buffer(0)  # normalise orientation / self-touching rings
        if not isinstance(poly, Polygon):
            continue
        ring = np.asarray(poly.exterior.coords)[:-1]
        base = float(np.nanmin(grid.sample(ring[:, 0], ring[:, 1])))
        height = round(_height(tags), 1)
        kind, slope = tags["building"], roofs.slope_for(tags, poly, height)
        out.append(_building(poly, round(base, 2), height, kind, slope)
                   | {"kind": kind, "slope": slope})
    return out


def roads(osm, frame, to_utm, near: Polygon) -> list[dict]:
    out = []
    for el in osm["elements"]:
        tags = el.get("tags", {})
        kind = tags.get("highway")
        if el["type"] != "way" or kind not in ROAD_WIDTHS or tags.get("area") == "yes":
            continue
        if tags.get("bridge") == "yes" or tags.get("tunnel") in ("yes", "building_passage"):
            continue
        line = LineString(_xz(frame, to_utm, el["geometry"]))
        if not line.intersects(near):
            continue
        clipped = line.intersection(near)
        for part in clipped.geoms if hasattr(clipped, "geoms") else [clipped]:
            if isinstance(part, LineString) and part.length > 1:
                out.append({"width": ROAD_WIDTHS[kind], "points": _round(np.asarray(part.coords))})
    return out


def clip_roads(road_list: list[dict], cut) -> list[dict]:
    """Removes the parts of roads inside `cut` (streets above a tunnel that was opened up)."""
    out = []
    for r in road_list:
        line = LineString(r["points"])
        if not line.intersects(cut):
            out.append(r)
            continue
        rest = line.difference(cut)
        for part in rest.geoms if hasattr(rest, "geoms") else [rest]:
            if isinstance(part, LineString) and part.length > 1:
                out.append({**r, "points": _round(np.asarray(part.coords))})
    return out


def trees(osm, frame, to_utm, grid, clip: Polygon, blockers: list, seed: int = 7) -> list[list[float]]:
    """Seeded random trees inside green areas; none on blockers (track, buildings, roads)."""
    rng = np.random.default_rng(seed)

    def green_kind(t):
        if t.get("natural") == "wood":
            return "wood"
        if t.get("landuse") == "forest":
            return "forest"
        if t.get("leisure") == "park":
            return "park"
        if t.get("landuse") in ("grass", "meadow", "village_green"):
            return "grass"
        return None

    tree = STRtree(blockers)
    out = []
    for tags, poly in polygons(osm, frame, to_utm, lambda t: green_kind(t) is not None):
        poly = poly.intersection(clip)
        if poly.is_empty:
            continue
        density, kinds = GREEN_DENSITY[green_kind(tags)]
        count = rng.poisson(poly.area * density)
        if count == 0:
            continue
        minx, minz, maxx, maxz = poly.bounds
        pts = rng.uniform((minx, minz), (maxx, maxz), size=(count * 3, 2))
        placed = 0
        for x, z in pts:
            if placed >= count:
                break
            p = Point(x, z)
            if not poly.contains(p) or len(tree.query(p, predicate="intersects")):
                continue
            kind = int(rng.choice(kinds))
            height = float(rng.uniform(9, 16) if kind == 0 else rng.uniform(6, 12))
            out.append([round(x, 2), round(z, 2), round(height, 1), kind])
            placed += 1
    keep = rng.choice(len(out), round(len(out) * TREE_SHARE), replace=False)
    out = [out[i] for i in sorted(keep)]
    for t in out:
        t.insert(2, round(float(grid.sample(t[0], t[1])), 2))  # [x, z, ground y, height, kind]
    return out


def clear_trees(tree_list: list[list[float]], line: LineString, gap: float) -> list[list[float]]:
    """The trees that stand at least `gap` metres from `line`, and wide ones further away, so
    that no crown reaches a passing train."""
    room = lambda t: max(gap, 2.0 + 0.36 * t[3])
    return [t for t in tree_list if line.distance(Point(t[0], t[1])) >= room(t)]


def in_place(before: list[list], after: list[list], rest: list) -> list:
    """All of `after` and then `rest`. The game picks looks by number, so where something from
    `before` is gone, one from the end of `rest` takes its number and the others keep theirs."""
    rest, out, more = list(rest), [], []
    for b, a in zip(before, after):
        out += a[: len(b)] + [rest.pop() for _ in range(len(b) - len(a))]
        more += a[len(b) :]
    return out + rest + more


def road_blockers(road_list) -> list:
    return [LineString(r["points"]).buffer(r["width"] / 2 + 1.0) for r in road_list]
