import json
from pathlib import Path

import numpy as np

from landscape import build, route
from landscape.terrain import Bed, Grid, carve, fill_sea

ASSETS = Path(__file__).resolve().parents[3] / "assets" / "stavanger_bryne"


def test_fill_sea():
    h = fill_sea(np.array([[np.nan, 0.0], [0.5, 12.0]], dtype=np.float32))
    assert h.tolist() == [[-3.0, -3.0], [0.5, 12.0]]


def test_carve_flattens_bed_and_blends_out():
    grid = Grid(np.full((60, 60), 20.0), -120.0, -120.0, 4.0)
    line = np.array([[0.0, -150.0], [0.0, 150.0]])
    s = np.array([0.0, 300.0])
    y = np.array([10.0, 10.0])
    out = carve(grid, [Bed(line, s, y, [])], inner=5.0, outer=22.0, bed_drop=0.03)
    assert abs(out.sample(0.0, 0.0) - 9.97) < 1e-6  # on the bed
    assert abs(out.sample(4.0, 0.0) - 9.97) < 1e-6
    assert abs(out.sample(24.0, 0.0) - 20.0) < 1e-6  # natural ground
    mid = out.sample(12.0, 0.0)
    assert 9.97 < mid < 20.0


def test_carve_skips_structures():
    grid = Grid(np.full((60, 60), 20.0), -120.0, -120.0, 4.0)
    line = np.array([[0.0, -150.0], [0.0, 150.0]])
    out = carve(grid, [Bed(line, np.array([0.0, 300.0]), np.array([10.0, 10.0]), [(100.0, 200.0)])],
                inner=5.0, outer=22.0, bed_drop=0.0)
    assert out.sample(0.0, 0.0) == 20.0  # s = 150 is under a bridge
    assert out.sample(0.0, -100.0) == 10.0  # s = 50


def test_carve_between_two_lines_follows_the_nearer_one():
    grid = Grid(np.full((60, 60), 20.0), -120.0, -120.0, 4.0)
    s = np.array([0.0, 300.0])
    bed = lambda x, y: Bed(np.array([[x, -150.0], [x, 150.0]]), s, np.array([y, y]), [])
    one = carve(grid, [bed(0.0, 10.0)], inner=5.0, outer=22.0, bed_drop=0.0)
    two = carve(grid, [bed(0.0, 10.0), bed(16.0, 12.0)], inner=5.0, outer=22.0, bed_drop=0.0)
    assert two.sample(0.0, 0.0) == one.sample(0.0, 0.0) == 10.0
    assert two.sample(16.0, 0.0) == 12.0
    # Natural ground far to the left as before; to the right the second line reaches further.
    assert two.sample(-12.0, 0.0) == one.sample(-12.0, 0.0)
    assert one.sample(28.0, 0.0) == 20.0 and two.sample(28.0, 0.0) < 20.0


def test_generated_assets_load():
    meta = json.loads((ASSETS / "terrain.json").read_text())
    raw = np.frombuffer((ASSETS / "terrain.bin").read_bytes(), dtype="<u2")
    assert raw.size == meta["cols"] * meta["rows"]
    track = json.loads((ASSETS / "track.json").read_text())
    names = [st["name"] for st in track["stations"]]
    assert names[0] == "Stavanger" and names[-1] == "Bryne" and len(names) == 11
    assert 29000 < track["length"] < 30500
    assert track["origin"] == list(build.ORIGIN)
    feats = json.loads((ASSETS / "features.json").read_text())
    assert {"water", "buildings", "roads", "trees"} <= feats.keys()


def test_carve_reaches_every_cell_near_a_winding_line():
    rng = np.random.default_rng(3)
    grid = Grid(rng.uniform(0, 9, (300, 150)), -300.0, -20.0, 4.0)
    t = np.linspace(0, 1100, 3000)
    line = np.stack([200 * np.sin(t / 200), t], axis=1)
    s = np.append(0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1)))
    out = carve(grid, [Bed(line, s, s / 500, [(300.0, 400.0)])], inner=5.0, outer=22.0, bed_drop=0.0)
    xs, zs = grid.centres()
    away = np.stack([np.hypot(xs - x, zs - z) for x, z in line[::3]])
    d, at = away.min(0), s[::3][away.argmin(0)]
    bed = (d < 4.5) & ~((at > 298) & (at < 402))
    assert bed.sum() > 500 and np.allclose(out.h[bed], at[bed] / 500, atol=0.01)
    assert (out.h[d > 23.5] == grid.h[d > 23.5]).all()


def _track():
    track = json.loads((ASSETS / "track.json").read_text())
    line = route.catmull_rom_open(np.array(track["points"]))
    return track, line, route.chainage(line)


def test_generated_line_starts_at_the_buffer_stop():
    track, line, _ = _track()
    # From there to the origin it is whole squares, which the ground keeps to as well.
    assert np.allclose(line[0, [0, 2]], -np.array(build.ORIGIN), atol=1e-3)
    assert all(v % 256 == 0 for v in build.ORIGIN)
    meta = json.loads((ASSETS / "terrain.json").read_text())
    # Today's ground had its first cell at (-2128.609, -1498) from the buffer stop.
    assert abs((meta["x0"] + 2128.609 + 128) % 256 - 128) < 0.01
    assert abs((meta["z0"] + 1498 + 128) % 256 - 128) < 0.01


def test_every_station_has_a_level_platform_for_the_train():
    track, line, s = _track()
    y = lambda at: np.interp(at, s, line[:, 1])
    for st in track["stations"]:
        ours = [p for p in track["platforms"] if p["s0"] - 50 <= st["s"] <= p["s1"] + 50]
        assert len(ours) == (2 if st["name"] == "Stavanger" else 1), st
        for p in ours:
            assert p["s1"] - p["s0"] >= 130 - 0.05, st
            at = np.arange(p["s0"], p["s1"] - 20, 5.0)
            assert np.abs(y(at + 20) - y(at)).max() < 0.009 * 20, st


def test_second_track_ends_on_ours_after_skeiane():
    track, line, s = _track()
    second = np.array(track["second_track"])
    at, away, _ = route.project(line[:, [0, 2]], s, second[-1, [0, 2]])
    skeiane = next(p for p in track["platforms"] if p["s0"] > 15000)
    assert skeiane["s1"] + 130 < at < 15700 and away < 0.05
    assert abs(second[-1, 1] - np.interp(at, s, line[:, 1])) < 0.05


def test_ground_meets_the_track_away_from_bridges():
    track, line, s = _track()
    meta = json.loads((ASSETS / "terrain.json").read_text())
    raw = np.frombuffer((ASSETS / "terrain.bin").read_bytes(), dtype="<u2")
    h = raw.reshape(meta["rows"], meta["cols"]) * meta["scale"] + meta["offset"]
    off = np.abs(Grid(h, meta["x0"], meta["z0"], meta["cell"]).sample(line[:, 0], line[:, 2]) - line[:, 1])
    for st in track["structures"]:
        if st["kind"] == "bridge":
            off[(s > st["s0"] - 30) & (s < st["s1"] + 30)] = 0
    assert off.max() < 0.5, s[off.argmax()]


def test_curves_after_sandnes_are_comfortable_at_the_limit():
    # As in src/route.rs, with the acceleration and the points 5 m apart from src/physics.rs
    # and src/track.rs.
    track, line, s = _track()
    at = lambda x: np.stack([np.interp(x, s, line[:, k]) for k in range(3)], axis=1)
    length = lambda v: np.linalg.norm(v, axis=1)
    end = max(p["s1"] for p in track["platforms"])
    for limit in track["speed_limits"]:
        x = np.arange(max(limit["s0"], build.FIRST_END), min(limit["s1"], end), 1.0)
        if not len(x):
            continue
        a, b, c = at(x - 5), at(x), at(x + 5)
        area = np.maximum(length(np.cross(b - a, c - a)) / 2, 1e-6)
        radius = length(b - a) * length(c - b) * length(c - a) / (4 * area)
        comfort = np.sqrt(2.2 * radius) * 3.6
        assert comfort.min() > limit["kmh"] - 4, x[comfort.argmin()]
