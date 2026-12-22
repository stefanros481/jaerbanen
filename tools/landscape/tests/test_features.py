import numpy as np
from shapely.geometry import LineString, Polygon, box

from landscape.features import (
    _height, clear_platforms, clear_trees, clip_roads, platform_polygon,
)


def test_clip_roads_cuts_crossing_drops_inside_keeps_outside():
    cut = box(-10, -10, 10, 10)
    crossing = {"width": 6.0, "points": [[-30.0, 0.0], [30.0, 0.0]]}
    inside = {"width": 4.0, "points": [[-5.0, 0.0], [5.0, 0.0]]}
    outside = {"width": 2.0, "points": [[20.0, 20.0], [40.0, 20.0]]}
    out = clip_roads([crossing, inside, outside], cut)
    assert out == [
        {"width": 6.0, "points": [[-30.0, 0.0], [-10.0, 0.0]]},
        {"width": 6.0, "points": [[10.0, 0.0], [30.0, 0.0]]},
        outside,
    ]


def _house(poly, kind):
    ring = [list(c) for c in poly.exterior.coords[:-1]]
    return {"rings": [ring], "roof": [0, 1, 2, 0, 2, 3], "base": 1.0, "height": 9.0, "kind": kind}


def test_platform_polygon_is_on_the_given_side():
    # Heading north (-z), so right is east (+x).
    z = np.linspace(0, -100, 51)
    line = np.stack([np.zeros_like(z), z], axis=1)
    p = {"s0": 20.0, "s1": 60.0, "side": 1.0, "inner": 2.0, "outer": 8.0}
    assert np.allclose(platform_polygon(line, -z, p).bounds, (2, -60, 8, -20))


def test_clear_platforms_trims_stations_and_drops_roofs():
    platform = box(2, -60, 8, -20)
    station = _house(box(4, -50, 20, -30), "train_station")
    roof = _house(box(1, -40, 9, -30), "roof")
    shed = _house(box(3, -58, 8.5, -55), "shed")
    far = _house(box(50, 0, 60, 10), "roof")
    out = clear_platforms([station, roof, shed, far], [platform])
    assert len(out) == 2 and all("kind" not in b for b in out)
    trimmed = Polygon(out[0]["rings"][0])
    assert trimmed.distance(platform) >= 0.29 and 220 < trimmed.area < 240
    assert out[1]["rings"] == far["rings"]


def test_cut_along_a_curved_platform_has_long_walls():
    # Platform edge with a 600 m radius and a corner every 2 m.
    a = np.arange(0, 100, 2) / 600
    edge = np.stack([600 - 600 * np.cos(a), 600 * np.sin(a)], axis=1)
    platform = Polygon(np.vstack([edge, edge[::-1] - [8, 0]]))
    [cut] = clear_platforms([_house(box(-2, 10, 30, 80), "train_station")], [platform])
    trimmed = Polygon(cut["rings"][0])
    assert len(cut["rings"][0]) < 12
    assert trimmed.distance(platform) >= 0.24


def test_garages_stay_without_windows_when_cut_back():
    platform = box(0, 0, 5, 40)
    cut = clear_platforms([_house(box(3, 0, 13, 10), k) for k in ("garage", "house")], [platform])
    assert [b.get("windowless", False) for b in cut] == [True, False]


def test_unmapped_garages_are_lower_than_houses():
    assert _height({"building": "house"}) == 9.0
    assert _height({"building": "garage"}) == 4.0
    assert _height({"building": "barn"}) == 6.0
    assert _height({"building": "garage", "building:levels": "2"}) == 7.0


def test_clear_trees_removes_only_those_near_the_line():
    line = LineString([(0, 0), (0, -100)])
    trees = [[4.0, -50.0, 0.0, 9.0, 1], [-6.0, -50.0, 0.0, 9.0, 1], [0.0, 20.0, 0.0, 9.0, 0]]
    assert clear_trees(trees, line, 5.0) == trees[1:]
