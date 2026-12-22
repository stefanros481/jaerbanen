"""Pitched roofs: the outline of a small house is split along the middle of its longest
direction, and that line is raised to a ridge. This gives gables for any outline."""

import mapbox_earcut as earcut
import numpy as np
from shapely.geometry import Polygon, box

LOW_KINDS = {
    "garage", "garages", "carport", "shed", "hut", "barn", "boathouse", "farm_auxiliary",
    "stable", "allotment_house",
}
HOUSE_KINDS = {
    "house", "detached", "semidetached_house", "terrace", "residential", "bungalow", "cabin",
    "farm", "static_caravan", "yes",
}
MAX_AREA = 250.0  # larger buildings keep a flat roof
MAX_HEIGHT = 10.0
HOUSE_SLOPE = 0.7  # rise per metre, 35 degrees
LOW_SLOPE = 0.45  # 24 degrees
MAX_RISE_SHARE = 0.4  # of the building's height
MIN_WALL = 2.2  # walls are never cut lower than this
MIN_RISE = 0.25  # a lower ridge is not worth drawing
SNAP = 0.05  # corners this close to the ridge count as part of it (m)


def slope_for(tags: dict, poly: Polygon, height: float) -> float | None:
    """Rise per metre of the roof of a building with these tags, or None for a flat roof."""
    kind = tags.get("building")
    if poly.interiors or poly.area >= MAX_AREA or height > MAX_HEIGHT:
        return None
    if tags.get("roof:shape") == "flat":
        return None
    if kind in LOW_KINDS:
        return LOW_SLOPE
    return HOUSE_SLOPE if kind in HOUSE_KINDS else None


def _middle(poly: Polygon) -> tuple[np.ndarray, np.ndarray]:
    """A point on the middle line of the outline's narrowest box, and the normal of that line."""
    c = np.asarray(poly.minimum_rotated_rectangle.exterior.coords)[:4]
    a, b = c[1] - c[0], c[2] - c[1]
    across = a if np.hypot(*a) < np.hypot(*b) else b
    return c.mean(axis=0), across / np.hypot(*across)


def pitched(poly: Polygon, height: float, slope: float) -> dict | None:
    """Pitched roof for a building without courtyards, or None if it has to be flat.

    `ridge` lists where the outline crosses the ridge, as [i, x, z] on the edge from corner
    i to the next one. `drop` is how far below the ridge the wall ends at each corner.
    `roof` holds triangles that index the corners followed by the ridge points."""
    if poly.interiors:
        return None
    ring = np.asarray(poly.exterior.coords)[:-1]
    n = len(ring)
    centre, normal = _middle(poly)
    d = (ring - centre) @ normal
    half = np.abs(d).max()
    rise = round(float(min(half * slope, height * MAX_RISE_SHARE, height - MIN_WALL)), 2)
    if rise < MIN_RISE:
        return None

    # Corners at the ridge are part of it; elsewhere the outline crosses it along an edge.
    d = np.where(np.abs(d) < SNAP, 0.0, d)
    crossings, ridge = [], []
    for i in range(n):
        j = (i + 1) % n
        if d[i] * d[j] < 0:
            p = ring[i] + (ring[j] - ring[i]) * d[i] / (d[i] - d[j])
            crossings.append(p)
            ridge.append([i, *np.round(p, 2).tolist()])
    points = np.concatenate([ring, np.reshape(crossings, (-1, 2))])
    drop = np.round(rise * np.abs(d) / half, 2)

    # Split in (along, across) coordinates, where the ridge is exactly at zero, and
    # triangulate each side with the points as they are written.
    along = (points - centre) @ np.array([-normal[1], normal[0]])
    local = np.stack([along, np.append(d, np.zeros(len(ridge)))], axis=1)
    outline = Polygon(local[:n])
    if not outline.is_valid:
        return None
    points = np.round(points, 2)
    roof = []
    for side in (box(-1e4, 0, 1e4, 1e4), box(-1e4, -1e4, 1e4, 0)):
        part = outline.intersection(side)
        for p in part.geoms if hasattr(part, "geoms") else [part]:
            if not isinstance(p, Polygon):
                continue
            gaps = [np.hypot(*(local - c).T) for c in np.asarray(p.exterior.coords)[:-1]]
            if max(g.min() for g in gaps) > 1e-3:
                return None
            ids = [int(g.argmin()) for g in gaps]
            idx = earcut.triangulate_float64(points[ids], np.array([len(ids)], np.uint32))
            roof += [ids[k] for k in idx]
    return {"roof": roof, "ridge": ridge, "drop": drop.tolist()}
