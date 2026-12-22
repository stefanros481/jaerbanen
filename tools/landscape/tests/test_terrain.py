import json
from pathlib import Path

import numpy as np

from landscape.terrain import Bed, Grid, carve, fill_sea

ASSETS = Path(__file__).resolve().parents[3] / "assets" / "stavanger_mariero"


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
    assert names[0] == "Stavanger" and names[-1] == "Mariero"
    assert 3000 < track["length"] < 6000
    feats = json.loads((ASSETS / "features.json").read_text())
    assert {"water", "buildings", "roads", "trees"} <= feats.keys()
