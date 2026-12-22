import json
import math
from pathlib import Path

import numpy as np
import pytest
from shapely.affinity import rotate
from shapely.geometry import Polygon, box

from landscape import roofs
from landscape.features import clear_platforms

FEATURES = Path(__file__).resolve().parents[3] / "assets/stavanger_mariero/features.json"
L_SHAPE = Polygon([(0, 0), (14, 0), (14, 6), (7, 6), (7, 11), (0, 11)])


def _areas(ring, roof):
    """Area of the outline, and of the roof triangles seen from above."""
    p = np.array(list(ring) + [r[1:] for r in roof["ridge"]])
    t = np.reshape(roof["roof"], (-1, 3))
    u, v = p[t[:, 1]] - p[t[:, 0]], p[t[:, 2]] - p[t[:, 0]]
    seen = np.abs(u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0]).sum() / 2
    return Polygon(ring).area, seen


def test_rectangle_gets_two_gables():
    roof = roofs.pitched(box(0, 0, 10, 6), 9.0, 0.7)
    assert roof["drop"] == [2.1] * 4
    assert sorted(r[1:] for r in roof["ridge"]) == [[0.0, 3.0], [10.0, 3.0]]
    assert len(roof["roof"]) == 4 * 3


@pytest.mark.parametrize("angle", [0, 17, 45, 90, 133])
@pytest.mark.parametrize("shape", [box(0, 0, 10, 6), L_SHAPE, L_SHAPE.reverse()])
def test_roof_covers_any_outline(shape, angle):
    poly = rotate(shape, angle)
    roof = roofs.pitched(poly, 9.0, 0.7)
    outline, seen = _areas(np.asarray(poly.exterior.coords)[:-1], roof)
    assert seen == pytest.approx(outline, abs=0.15)
    assert min(roof["drop"]) >= 0 and len(roof["ridge"]) >= 2


def test_outline_with_a_side_along_the_ridge():
    # The jog lies on the middle line, slightly off it at one end.
    poly = Polygon([(0, 0), (12, 0), (12, 6), (7, 6), (7, 3.0), (3, 3.03), (3, 6), (0, 6)])
    roof = roofs.pitched(poly, 9.0, 0.7)
    outline, seen = _areas(np.asarray(poly.exterior.coords)[:-1], roof)
    assert seen == pytest.approx(outline, abs=0.15)
    assert roof["drop"][4:6] == [0.0, 0.0]


def test_rise_is_limited_for_wide_and_low_buildings():
    assert max(roofs.pitched(box(0, 0, 15, 14), 9.0, 0.7)["drop"]) == pytest.approx(3.6)
    assert max(roofs.pitched(box(0, 0, 7, 6), 3.0, 0.45)["drop"]) == pytest.approx(0.8)
    assert roofs.pitched(box(0, 0, 7, 6), 2.4, 0.45) is None


def test_only_small_houses_are_pitched():
    small, large = box(0, 0, 10, 10), box(0, 0, 20, 20)
    yard = Polygon(small.exterior, [box(4, 4, 6, 6).exterior])
    assert roofs.slope_for({"building": "house"}, small, 9.0) == roofs.HOUSE_SLOPE
    assert roofs.slope_for({"building": "garage"}, small, 9.0) == roofs.LOW_SLOPE
    assert roofs.slope_for({"building": "house", "roof:shape": "flat"}, small, 9.0) is None
    assert roofs.slope_for({"building": "house"}, large, 9.0) is None
    assert roofs.slope_for({"building": "house"}, small, 12.0) is None
    assert roofs.slope_for({"building": "house"}, yard, 9.0) is None
    for kind in ("apartments", "office", "retail", "commercial"):
        assert roofs.slope_for({"building": kind}, small, 9.0) is None


def test_house_cut_back_by_a_platform_gets_a_new_roof():
    ring = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]]
    house = {"rings": [ring], "roof": [], "base": 1.0, "height": 9.0, "kind": "house", "slope": 0.7}
    [cut] = clear_platforms([house], [box(-5, -5, 20, 2)])
    assert set(cut) == {"rings", "roof", "base", "height", "ridge", "drop"}
    assert len(cut["drop"]) == len(cut["rings"][0]) and cut["height"] == 9.0
    outline, seen = _areas(cut["rings"][0], cut)
    assert seen == pytest.approx(outline, abs=0.15) and outline < 60


def test_real_roofs_cover_their_outlines():
    pitched = [b for b in json.loads(FEATURES.read_text())["buildings"] if "drop" in b]
    assert len(pitched) > 4000
    for b in pitched:
        outline, seen = _areas(b["rings"][0], b)
        assert seen == pytest.approx(outline, abs=0.15)
        rise = max(b["drop"])
        assert math.isclose(min(b["drop"] + [0.0] * len(b["ridge"])), 0.0)
        assert b["height"] - rise >= roofs.MIN_WALL - 0.01
