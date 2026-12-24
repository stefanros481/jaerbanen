import numpy as np

from landscape import route
from landscape.geo import Frame, to_utm, to_wgs


def test_projection_round_trip():
    lon, lat = 5.7322, 58.9666
    e, n = to_utm(lon, lat)
    lon2, lat2 = to_wgs(e, n)
    assert abs(lon2 - lon) < 1e-8 and abs(lat2 - lat) < 1e-8
    frame = Frame(e, n)
    x, z = frame.to_local(e + 10, n + 20)  # 10 m east, 20 m north
    assert (float(x), float(z)) == (10.0, -20.0)
    e2, n2 = frame.to_utm(x, z)
    assert abs(e2 - e - 10) < 1e-6 and abs(n2 - n - 20) < 1e-6


def test_cap_grade_limits_slope_both_ways():
    s = np.arange(0, 1000, 20.0)
    y = np.where(s < 500, 0.0, 30.0)  # a 30 m step
    out = route.cap_grade(y, np.diff(s), 0.025)
    assert np.all(np.abs(np.diff(out)) <= 0.025 * 20 + 1e-9)


def test_profile_bridges_structures_and_smooths():
    s = np.arange(0, 2000, 20.0)
    ground = np.full_like(s, 10.0)
    structure = (s > 800) & (s < 1000)
    ground[structure] = -5.0  # a valley under a bridge must not pull the line down
    y = route.profile(s, ground, structure, 200.0, 0.025)
    assert np.allclose(y, 10.0)


def test_smoothing_moves_points_little_and_keeps_ends():
    # A polyline with a sharp 90 degree corner, sampled every 2 m.
    a = np.stack([np.arange(0, 400, 2.0), np.zeros(200)], 1)
    b = np.stack([np.full(200, 400.0), np.arange(0, 400, 2.0)], 1)
    raw = np.concatenate([a, b])
    out = route.smooth(raw, 10)
    assert np.allclose(out[0], raw[0]) and np.allclose(out[-1], raw[-1])
    # On real track (radius >= ~200 m) shifts are far smaller; even this corner stays near.
    assert np.max(np.linalg.norm(out - raw, axis=1)) < 8.0
    curve = np.stack([300 * np.cos(np.linspace(0, 1.5, 300)), 300 * np.sin(np.linspace(0, 1.5, 300))], 1)
    assert np.max(np.linalg.norm(route.smooth(curve, 10) - curve, axis=1)) < 3.0


def test_catmull_rom_passes_through_control_points():
    ctrl = np.array([[0.0, 0.0], [20.0, 1.0], [40.0, 4.0], [60.0, 9.0]])
    dense = route.catmull_rom_open(ctrl)
    assert len(dense) == 3 * route.SAMPLES_PER_SEGMENT + 1
    assert np.allclose(dense[:: route.SAMPLES_PER_SEGMENT], ctrl)


def test_project_gives_chainage_distance_and_side():
    dense = np.array([[0.0, 0.0], [0.0, -100.0]])  # heading north (-z)
    s = route.chainage(dense)
    ch, d, side = route.project(dense, s, (3.0, -40.0))  # east of the line = right
    assert abs(ch - 40) < 1e-9 and abs(d - 3) < 1e-9 and side == 1.0
    assert route.project(dense, s, (-3.0, -40.0))[2] == -1.0


def test_dedupe_platforms_keeps_nearest_edge():
    p = lambda s0, s1, side, inner: {"s0": s0, "s1": s1, "side": side, "inner": inner, "outer": inner + 8}
    out = route.dedupe_platforms([p(0, 200, -1, 3.8), p(0, 210, -1, 1.9), p(0, 200, 1, 1.7), p(500, 600, -1, 4.0)])
    assert sorted((q["side"], q["inner"]) for q in out) == [(-1, 1.9), (-1, 4.0), (1, 1.7)]


def test_shortest_path_follows_graph():
    adj = {1: [(2, 1.0, None), (3, 5.0, None)], 2: [(1, 1.0, None), (3, 1.0, "bridge")], 3: [(1, 5.0, None), (2, 1.0, "bridge")]}
    assert route.shortest_path(adj, 1, 3) == [(1, None), (2, None), (3, "bridge")]


def test_shortest_path_cannot_reverse_at_a_switch():
    # Main line 1-2-3-4 east; a short spur from 2 back west to 5, which joins 4 via a long
    # detour 5-6-4. Undirected, 1-2-5-... is never shorter here, so instead check that a
    # U-turn shortcut is refused: goal 7 hangs off 2 pointing back west.
    coords = {1: (0, 0), 2: (100, 0), 3: (200, 0), 7: (10, 5), 8: (400, 5), 9: (310, 0)}
    adj = {}
    def link(a, b):
        d = ((coords[a][0] - coords[b][0]) ** 2 + (coords[a][1] - coords[b][1]) ** 2) ** 0.5
        adj.setdefault(a, []).append((b, d, None))
        adj.setdefault(b, []).append((a, d, None))
    for a, b in [(1, 2), (2, 3), (2, 7), (3, 9), (9, 8)]:
        link(a, b)
    # Undirected: 1 -> 2 -> 7 (a sharp reversal at 2).
    assert [n for n, _ in route.shortest_path(adj, 1, 7)] == [1, 2, 7]
    # Direction aware: no way to reach 7 without reversing.
    import pytest
    with pytest.raises(ValueError):
        route.shortest_path(adj, 1, 7, coords)
    assert [n for n, _ in route.shortest_path(adj, 1, 8, coords)] == [1, 2, 3, 9, 8]


def test_speed_limits_join_edges_and_fill_gaps():
    edges = [(0.0, 9.0, 40), (9.0, 20.0, None), (20.0, 30.0, 40), (30.0, 50.0, 100),
             (50.0, 80.0, 100), (80.0, 90.0, 60)]
    assert route.speed_limits(edges, 70.0) == [
        {"s0": 0.0, "s1": 30.0, "kmh": 40}, {"s0": 30.0, "s1": 70.0, "kmh": 100}]


def test_edge_speeds_work_both_ways():
    way = {"type": "way", "nodes": [1, 2], "tags": {"railway": "rail", "maxspeed": "40"}}
    assert route.edge_speeds({"elements": [way]}) == {(1, 2): 40, (2, 1): 40}


def _double_track():
    """Our track 1-2-...-6 and the second one 11-12-13-14 beside it, which joins ours at 5. A
    crossover 12-3 would be shorter, and a loop 6-20-21-6 further on belongs to neither."""
    coords = {k: (0.0, -100.0 * k) for k in range(1, 8)}
    coords |= {10 + k: (5.0 + (k == 3) * 30, -100.0 * k) for k in (1, 2, 3, 4)}
    coords |= {20: (-5.0, -620.0), 21: (-5.0, -680.0)}
    way = lambda ref, *nodes: {"type": "way", "nodes": list(nodes), "tags": {"railway:track_ref": ref}}
    osm = {"elements": [way("2", 1, 2, 3, 4, 5, 6, 7), way("1", 12, 11), way("1", 12, 13, 14, 5),
                        way("3", 12, 3), way("1", 6, 20, 21, 7)]}
    adj = {}
    for el in osm["elements"]:
        for a, b in zip(el["nodes"], el["nodes"][1:]):
            d = float(np.hypot(*np.subtract(coords[a], coords[b])))
            adj.setdefault(a, []).append((b, d, None))
            adj.setdefault(b, []).append((a, d, None))
    return osm, coords, adj


def test_second_path_keeps_off_our_track_and_ends_where_it_joins():
    osm, coords, adj = _double_track()
    # The loop has a track 1 too, but starts further south.
    path = route.second_path(osm, coords, adj, [1, 2, 3, 4, 5, 6, 7])
    assert [n for n, _ in path] == [11, 12, 13, 14, 5]


def test_second_track_bends_into_ours():
    # Ours runs straight north, with the corners of the map far apart; the other comes in at 1:15.
    line = np.array([[0.0, 0.0], [0.0, -250.0], [0.0, -300.0], [0.0, -600.0]])
    pts = np.array([[4.0, 0.0], [4.0, -190.0], [0.0, -250.0]])
    out = route.run_together(pts, line, 10)
    assert np.allclose(out[0], pts[0]) and abs(out[-1, 0]) < 0.01
    assert -275 < out[-1, 1] < -262
    assert (np.diff(out[:, 0]) <= 1e-9).all() and (np.diff(out[:, 1]) < 0).all()
    # No corner: the direction changes little from each 2 m to the next.
    heading = np.unwrap(np.arctan2(*np.diff(out, axis=0).T))
    assert np.abs(np.diff(heading)).max() < 2 / 300


def test_beside_line_follows_its_height_and_length():
    line = np.array([[0.0, 1.0, 0.0], [0.0, 3.0, -100.0], [0.0, 3.0, -200.0]])
    s = route.chainage(line)
    pts = np.stack([np.full(151, 5.0), -np.arange(-20.0, 282.0, 2.0)], axis=1)
    ctrl = route.beside_line(pts, line, s, 20.0)
    assert np.allclose(ctrl[0], [5, 1, 20])  # level before the line starts
    assert abs(ctrl[-1, 2] + 200) <= 2.0 and np.allclose(ctrl[:, 0], 5)
    assert np.allclose(ctrl[:, 1], np.interp(-ctrl[:, 2], [0, 100], [1, 3]), atol=1e-3)


def test_platform_beside_measures_from_the_line_it_serves():
    z = np.linspace(0, -200, 101)
    line = np.stack([np.zeros_like(z), z], axis=1)
    outline = [(8.0, -40.0), (14.0, -40.0), (14.0, -140.0), (8.0, -140.0)]
    assert route.platform_beside(outline, line, -z) is None
    other = line + [16.0, 0.0]
    assert route.platform_beside(outline, other, -z) == {
        "s0": 40.0, "s1": 140.0, "side": -1.0, "inner": 2.0, "outer": 8.0}


def test_project_finds_the_nearest_of_all_places():
    t = np.linspace(0, 6, 5000)
    dense = np.stack([300 * np.sin(t), -400 * t], axis=1)
    s = route.chainage(dense)
    fine = np.arange(0, s[-1], 0.05)
    places = np.stack([np.interp(fine, s, dense[:, k]) for k in (0, 1)], axis=1)
    for pt in np.random.default_rng(1).uniform((-500, -2600), (500, 200), (200, 2)):
        _, d, _ = route.project(dense, s, pt)
        assert abs(d - np.linalg.norm(places - pt, axis=1).min()) < 0.05


def test_dips_are_valleys_but_not_hills_or_slopes():
    s = np.arange(0, 3000, 20.0)
    ground = 5 + 0.003 * s
    valley, hill = (s > 1000) & (s < 1300), (s > 2000) & (s < 2200)
    ground[valley] -= 4.0
    ground[hill] += 4.0
    assert (route.dips(s, ground, 400.0, 1.5) == valley).all()
    assert not route.dips(s, 0.02 * s, 400.0, 1.5).any()


def test_a_platform_beyond_the_other_track_is_not_ours():
    z = np.linspace(0, -200, 101)
    line, s = np.stack([np.zeros_like(z), z], axis=1), -z
    platform = lambda side, inner: {"s0": 40.0, "s1": 140.0, "side": side, "inner": inner, "outer": inner + 8}
    near, far = line + [4.5, 0.0], line + [13.0, 0.0]
    assert route.beyond(platform(1.0, 5.9), line, s, near, s)
    assert not route.beyond(platform(1.0, 1.7), line, s, far, s)  # an island between the tracks
    assert not route.beyond(platform(-1.0, 5.9), line, s, near, s)


def test_beside_line_may_end_before_the_line():
    line = np.array([[0.0, 1.0, 0.0], [0.0, 3.0, -100.0], [0.0, 3.0, -200.0]])
    pts = np.stack([np.linspace(5, 0, 41), -np.linspace(0, 80, 41)], axis=1)
    ctrl = route.beside_line(pts, line, route.chainage(line), 20.0)
    assert np.allclose(ctrl[-1], [0, 2.6, -80], atol=1e-3)


def test_steps_do_not_move_when_the_line_gets_longer():
    short = np.array([[0.0, 0.0], [0.0, -95.0]])
    long = np.concatenate([short, [[40.0, -300.0]]])
    a, b = route.steps(short, 20.0), route.steps(long, 20.0)
    assert np.allclose(a[:, 1], [0, -20, -40, -60, -80]) and np.allclose(b[: len(a)], a)


def test_short_platforms_grow_about_their_middle():
    p = {"s0": 100.0, "s1": 187.0, "side": 1.0, "inner": 1.7, "outer": 6.0}
    assert route.lengthen(p, 130.0, []) == p | {"s0": 78.5, "s1": 208.5}
    assert route.lengthen(p, 80.0, []) == p


def test_a_platform_grows_away_from_a_bridge():
    p = {"s0": 100.0, "s1": 187.0, "side": 1.0, "inner": 1.7, "outer": 6.0}
    out = route.lengthen(p, 130.0, [(200.0, 220.0)])
    assert out["s1"] <= 200 and out["s0"] <= 100 and out["s1"] >= 187
    assert out["s1"] - out["s0"] == 130
    # Bridges on both sides: nothing helps, so about the middle after all.
    assert route.lengthen(p, 130.0, [(80.0, 95.0), (190.0, 220.0)])["s0"] == 78.5


def test_even_out_takes_a_kink_away_and_leaves_the_rest():
    # A curve of 600 m radius with one point 15 cm off.
    a = np.arange(40) * 20 / 600
    curve = 600 * np.stack([np.cos(a), np.sin(a)], axis=1)
    kinked = curve.copy()
    kinked[20] *= 1 - 0.15 / 600
    s = route.chainage(kinked)
    out = route.even_out(kinked, s, (300.0, 500.0))
    inside = (s >= 300) & (s <= 500)
    assert (out[~inside] == kinked[~inside]).all()
    assert np.linalg.norm(out - kinked, axis=1).max() < 0.15
    bend = lambda p: np.linalg.norm(np.diff(p, 2, axis=0), axis=1).max()
    even = bend(curve)
    assert bend(out) - even < 0.4 * (bend(kinked) - even)
