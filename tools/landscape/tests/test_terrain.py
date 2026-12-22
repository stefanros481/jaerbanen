import json
from pathlib import Path

import numpy as np

from landscape.terrain import Bed, Grid, carve, fill_sea

ASSETS = Path(__file__).resolve().parents[3] / "assets" / "stavanger_sandnes"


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
    assert names[0] == "Stavanger" and names[-1] == "Sandnes sentrum"
    assert 14000 < track["length"] < 16000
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
