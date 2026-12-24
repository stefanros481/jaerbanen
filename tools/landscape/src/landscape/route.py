"""The drivable line: OSM rail graph -> shortest path -> smoothed control points -> profile."""

import heapq
import math

import numpy as np

SAMPLES_PER_SEGMENT = 64  # must match src/track.rs
EVENNESS = 0.5  # how much an even bend counts against staying in place, in `even_out`


def rail_graph(osm: dict, to_utm):
    """Graph of main-line track (railway=rail without a service tag).
    Returns (coords: node id -> (e, n), adj: node id -> [(other, length, structure)])."""
    coords: dict[int, tuple[float, float]] = {}
    adj: dict[int, list] = {}
    for el in osm["elements"]:
        tags = el.get("tags", {})
        if el["type"] != "way" or tags.get("railway") != "rail" or "service" in tags:
            continue
        structure = "tunnel" if tags.get("tunnel") == "yes" else (
            "bridge" if tags.get("bridge") == "yes" else None
        )
        ids = el["nodes"]
        for nid, g in zip(ids, el["geometry"]):
            coords[nid] = to_utm(g["lon"], g["lat"])
        for a, b in zip(ids, ids[1:]):
            d = math.dist(coords[a], coords[b])
            adj.setdefault(a, []).append((b, d, structure))
            adj.setdefault(b, []).append((a, d, structure))
    return coords, adj


def edge_speeds(osm: dict) -> dict[tuple[int, int], int]:
    """Speed limit (km/h) per edge between neighbouring nodes, in both directions."""
    speeds = {}
    for el in osm["elements"]:
        tags = el.get("tags", {})
        if el["type"] != "way" or tags.get("railway") != "rail":
            continue
        limit = tags.get("maxspeed", "")
        if limit.isdigit():
            for a, b in zip(el["nodes"], el["nodes"][1:]):
                speeds[a, b] = speeds[b, a] = int(limit)
    return speeds


def speed_limits(edges, length: float) -> list[dict]:
    """Joins (from, to, km/h) edges in order of chainage into the fewest ranges covering
    0..length. An edge without a limit (None) keeps the one before it."""
    out: list[dict] = []
    for a, _, kmh in edges:
        if a < length and kmh is not None and (not out or out[-1]["kmh"] != kmh):
            if out:
                out[-1]["s1"] = round(a, 1)
            out.append({"s0": round(a, 1) if out else 0.0, "s1": round(length, 1), "kmh": kmh})
    return out


def shortest_path(adj, start: int, goal, coords=None, max_turn_deg: float = 45.0):
    """Dijkstra to `goal` (a node id or a set of them); returns
    [(node, structure of the edge arriving at node)].

    With `coords`, the search is direction aware: a train cannot reverse at a switch, so
    consecutive edges may not turn by more than `max_turn_deg`."""

    def turn_ok(prev, u, v) -> bool:
        if coords is None or prev is None:
            return True
        a = (coords[u][0] - coords[prev][0], coords[u][1] - coords[prev][1])
        b = (coords[v][0] - coords[u][0], coords[v][1] - coords[u][1])
        na, nb = math.hypot(*a), math.hypot(*b)
        if na < 1e-9 or nb < 1e-9:
            return True
        cos = (a[0] * b[0] + a[1] * b[1]) / (na * nb)
        return cos >= math.cos(math.radians(max_turn_deg))

    goals = goal if isinstance(goal, (set, frozenset)) else {goal}
    # States are (node, previous node) so the direction of travel is known.
    start_state = (start, None)
    dist = {start_state: 0.0}
    prev: dict = {}
    queue = [(0.0, 0, start_state)]
    counter = 1
    end = None
    while queue:
        d, _, state = heapq.heappop(queue)
        u, came_from = state
        if u in goals:
            end = state
            break
        if d > dist[state]:
            continue
        for v, w, kind in adj.get(u, []):
            if v == came_from or not turn_ok(came_from, u, v):
                continue
            nxt = (v, u)
            nd = d + w
            if nd < dist.get(nxt, math.inf):
                dist[nxt] = nd
                prev[nxt] = (state, kind)
                heapq.heappush(queue, (nd, counter, nxt))
                counter += 1
    if end is None:
        raise ValueError("no rail path between start and goal")
    path = []
    state = end
    while state != start_state:
        before, kind = prev[state]
        path.append((state[0], kind))
        state = before
    path.append((start, None))
    return path[::-1]


def second_path(osm: dict, coords, adj, own: list[int]):
    """The path of the line's second track: from the outer platform track at Stavanger (the
    northern end of track 1) to the last place where it joins our track, whose nodes are `own`
    in order. It touches none of the others."""
    ours = set(own)
    outer = {n for el in osm["elements"]
             if el.get("tags", {}).get("railway:track_ref") == "1" for n in el["nodes"] if n in adj}
    start = max(outer - ours, key=lambda n: coords[n][1])
    beside, todo = {start}, [start]
    while todo:
        for n, _, _ in adj[todo.pop()]:
            if n not in beside and n not in ours:
                beside.add(n)
                todo.append(n)
    joins = [n for n in own if any(e[0] in beside for e in adj[n])]
    if not joins:
        raise ValueError("the second track never joins ours")
    end = joins[-1]
    free = {n: [e for e in adj[n] if e[0] in beside or e[0] == end] for n in beside}
    return shortest_path(free, start, end, coords)


def run_together(pts: np.ndarray, line: np.ndarray, half_window: int) -> np.ndarray:
    """Smooths a track along `pts` that ends on a corner of `line`, both unsmoothed. It bends
    into the line as at a switch, and ends where it has come to lie on it."""
    s = chainage(line)
    at, _, _ = project(line, s, pts[-1])
    on = at + 2.0 * np.arange(1, 2 * half_window + 1)
    on = np.stack([np.interp(on, s, line[:, k]) for k in (0, 1)], axis=1)
    return smooth(np.concatenate([resample(pts, 2.0), on]), half_window)[:-half_window]


def beside_line(pts: np.ndarray, line: np.ndarray, s: np.ndarray, step: float) -> np.ndarray:
    """Control points (x, y, z) of a track along `pts` (x, z), up to the end of the dense
    `line` (x, y, z) with chainage `s`. It gets the height of the line where that is nearest."""
    xz = line[:, [0, 2]]
    keep = [i for i, p in enumerate(pts) if project(xz, s, p)[0] < s[-1]]
    ctrl = resample(pts[: keep[-1] + 1], step)
    y = [np.interp(project(xz, s, p)[0], s, line[:, 1]) for p in ctrl]
    return np.stack([ctrl[:, 0], y, ctrl[:, 1]], axis=1)


def nearest_node(coords, e: float, n: float) -> int:
    return min(coords, key=lambda k: (coords[k][0] - e) ** 2 + (coords[k][1] - n) ** 2)


def chainage(pts: np.ndarray) -> np.ndarray:
    """Cumulative length along a polyline of shape (N, D)."""
    return np.concatenate([[0.0], np.cumsum(np.linalg.norm(np.diff(pts, axis=0), axis=1))])


def resample(pts: np.ndarray, step: float) -> np.ndarray:
    """Points every `step` metres along the polyline (last point kept)."""
    s = chainage(pts)
    n = max(2, int(math.ceil(s[-1] / step)) + 1)
    t = np.linspace(0.0, s[-1], n)
    return np.stack([np.interp(t, s, pts[:, k]) for k in range(pts.shape[1])], axis=1)


def steps(pts: np.ndarray, step: float) -> np.ndarray:
    """Points exactly every `step` metres along the polyline, so that they stay where they are
    when it gets longer. What is left at the end is dropped."""
    s = chainage(pts)
    t = np.arange(0.0, s[-1], step)
    return np.stack([np.interp(t, s, pts[:, k]) for k in range(pts.shape[1])], axis=1)


def smooth(pts: np.ndarray, half_window: int) -> np.ndarray:
    """Moving average with a window that shrinks towards the ends; endpoints stay fixed."""
    out = pts.copy()
    n = len(pts)
    for i in range(1, n - 1):
        h = min(half_window, i, n - 1 - i)
        out[i] = pts[i - h : i + h + 1].mean(axis=0)
    return out


def even_out(ctrl: np.ndarray, s: np.ndarray, stretch: tuple[float, float]) -> np.ndarray:
    """Moves the control points within `stretch` a little, so that the curve there bends evenly.
    `s` is the chainage of each point. The others stay exactly where they are."""
    inside = np.nonzero((s >= stretch[0]) & (s <= stretch[1]))[0]
    around = np.arange(inside[0] - 3, inside[-1] + 4)
    free, fixed = slice(3, -3), np.r_[0:3, len(around) - 3 : len(around)]
    # Least squares: near the old places, but with small third differences.
    change = np.diff(np.eye(len(around)), 3, axis=0)
    a = (np.eye(len(around)) + EVENNESS * change.T @ change)[free]
    old = ctrl[around]
    out = ctrl.copy()
    out[inside] = np.linalg.solve(a[:, free], old[free] - a[:, fixed] @ old[fixed])
    return out


def catmull_rom_open(ctrl: np.ndarray) -> np.ndarray:
    """Dense open Catmull-Rom curve through `ctrl` (N, D), mirroring the end points as
    phantoms. Same sampling as `Track::open_line` in src/track.rs."""
    p = np.concatenate([[2 * ctrl[0] - ctrl[1]], ctrl, [2 * ctrl[-1] - ctrl[-2]]])
    t = (np.arange(1, SAMPLES_PER_SEGMENT + 1) / SAMPLES_PER_SEGMENT)[:, None]
    t2, t3 = t * t, t * t * t
    out = [ctrl[:1]]
    for i in range(1, len(p) - 2):
        p0, p1, p2, p3 = p[i - 1], p[i], p[i + 1], p[i + 2]
        out.append(
            0.5
            * (
                2 * p1
                + (-p0 + p2) * t
                + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2
                + (-p0 + 3 * p1 - 3 * p2 + p3) * t3
            )
        )
    return np.concatenate(out)


def project(dense: np.ndarray, s: np.ndarray, pt) -> tuple[float, float, float]:
    """Projects a 2D point onto a dense polyline. Returns (chainage, distance, side)
    where side is +1 if the point lies to the right of the direction of travel."""
    pt = np.asarray(pt, dtype=float)
    # Only the stretches around the nearest of some places along the line can hold it.
    n = SAMPLES_PER_SEGMENT
    away = np.linalg.norm(dense[::n] - pt, axis=1)
    close = np.nonzero(away <= away.min() + n * np.diff(s).max())[0] * n
    first, last = max(0, close[0] - n), close[-1] + n + 1
    dense, s = dense[first:last], s[first:last]
    a, b = dense[:-1], dense[1:]
    ab = b - a
    t = np.clip(((pt - a) * ab).sum(1) / np.maximum((ab * ab).sum(1), 1e-12), 0, 1)
    q = a + ab * t[:, None]
    d = np.linalg.norm(q - pt, axis=1)
    i = int(np.argmin(d))
    cross = ab[i, 0] * (pt[1] - a[i, 1]) - ab[i, 1] * (pt[0] - a[i, 0])
    return float(s[i] + t[i] * (s[i + 1] - s[i])), float(d[i]), (1.0 if cross > 0 else -1.0)


def cap_grade(y: np.ndarray, ds: np.ndarray, grade: float) -> np.ndarray:
    """Limits |dy/ds| to `grade` with a forward then a backward pass."""
    y = y.copy()
    for i in range(len(y) - 1):
        lim = grade * ds[i]
        y[i + 1] = np.clip(y[i + 1], y[i] - lim, y[i] + lim)
    for i in range(len(y) - 2, -1, -1):
        lim = grade * ds[i]
        y[i] = np.clip(y[i], y[i + 1] - lim, y[i + 1] + lim)
    return y


def profile(s: np.ndarray, ground: np.ndarray, structure: np.ndarray, window_m: float, grade: float):
    """Track heights at chainages `s`: ground bridged linearly over structures, low-passed
    over `window_m` and capped to `grade`."""
    g = ground.astype(float).copy()
    ok = ~structure & ~np.isnan(g)
    g = np.interp(s, s[ok], g[ok])
    out = np.empty_like(g)
    half = window_m / 2
    for i, si in enumerate(s):
        h = min(half, si - s[0], s[-1] - si)
        m = (s >= si - h) & (s <= si + h)
        out[i] = g[m].mean()
    return cap_grade(out, np.diff(s), grade)


def dips(s: np.ndarray, ground: np.ndarray, width: float, depth: float) -> np.ndarray:
    """Where the ground drops by more than `depth` and comes back up within `width` metres: the
    railway crosses that on a bridge or a viaduct, even if the map does not say so."""
    half = width / 2
    # Level beyond both ends, or a slope there would look like one side of a valley.
    before, after = s[0] - np.arange(width, 0, -20.0), s[-1] + np.arange(20.0, width + 1, 20.0)
    long = np.concatenate([before, s, after])
    level = np.concatenate([np.full(len(before), ground[0]), ground, np.full(len(after), ground[-1])])

    def window(values, pick):
        return np.array([pick(values[(long >= x - half) & (long <= x + half)]) for x in long])

    filled = window(window(level, np.max), np.min)[len(before) : len(before) + len(s)]
    return filled - ground > depth


def beyond(platform: dict, line_xz: np.ndarray, s: np.ndarray, other_xz: np.ndarray,
           other_s: np.ndarray) -> bool:
    """Whether another track lies between the line and one of its platforms, which then
    serves that track."""
    middle = (platform["s0"] + platform["s1"]) / 2
    i = min(int(np.searchsorted(s, middle)), len(s) - 1)
    at = line_xz[i]
    chainage_there, away, _ = project(other_xz, other_s, at)
    there = np.array([np.interp(chainage_there, other_s, other_xz[:, k]) for k in (0, 1)])
    side = project(line_xz, s, there)[2]
    return side == platform["side"] and away < platform["inner"]


def platform_beside(pts, line_xz: np.ndarray, s: np.ndarray) -> dict | None:
    """Extent of a platform outline along and beside a line; None if the platform is more than
    6 m away and so serves another track."""
    proj = [project(line_xz, s, p) for p in pts]
    dists = np.array([d for _, d, _ in proj])
    if dists.min() > 6.0:
        return None
    inner = max(1.65, float(dists.min()))
    return {
        "s0": round(min(s for s, _, _ in proj), 1),
        "s1": round(max(s for s, _, _ in proj), 1),
        "side": 1.0 if np.mean([side for _, _, side in proj]) > 0 else -1.0,
        "inner": round(inner, 2),
        "outer": round(float(min(dists.max(), inner + 12.0)), 2),
    }


def dedupe_platforms(platforms: list[dict]) -> list[dict]:
    """Of platforms on the same side whose chainage ranges overlap, keeps the one whose edge
    is nearest the track (the others belong to neighbouring tracks)."""
    kept: list[dict] = []
    for p in sorted(platforms, key=lambda p: p["inner"]):
        clash = any(
            q["side"] == p["side"] and p["s0"] < q["s1"] and q["s0"] < p["s1"] for q in kept
        )
        if not clash:
            kept.append(p)
    return sorted(kept, key=lambda p: p["s0"])


def lengthen(platform: dict, shortest: float, bridges: list[tuple[float, float]]) -> dict:
    """A platform of at least `shortest` metres. A shorter one grows to both sides alike, or
    more to one side if that keeps it off a bridge."""
    s0, s1 = platform["s0"], platform["s1"]
    more = shortest - (s1 - s0)
    if more <= 0:
        return platform
    clear = lambda a: not any(a < b1 and b0 < a + shortest for b0, b1 in bridges)
    starts = sorted(np.linspace(s0 - more, s0, 41), key=lambda a: abs(a - (s0 - more / 2)))
    start = round(float(next(filter(clear, starts), starts[0])), 1)
    return platform | {"s0": start, "s1": round(start + shortest, 1)}
