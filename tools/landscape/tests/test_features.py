from shapely.geometry import box

from landscape.features import clip_roads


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
