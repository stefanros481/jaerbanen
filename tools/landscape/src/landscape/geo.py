"""Coordinate handling: WGS84 <-> UTM 32N (EPSG:25832) <-> the game's local frame.

Local frame: origin about the middle of the line (`ORIGIN` in build.py), +X east, -Z north, Y up
(metres above sea level, so the sea sits at Y = 0).
"""

from dataclasses import dataclass

import numpy as np
from pyproj import Transformer

_TO_UTM = Transformer.from_crs(4326, 25832, always_xy=True)
_TO_WGS = Transformer.from_crs(25832, 4326, always_xy=True)


def to_utm(lon, lat):
    """WGS84 lon/lat (scalars or arrays) to UTM 32N easting/northing."""
    return _TO_UTM.transform(lon, lat)


def to_wgs(e, n):
    """UTM 32N easting/northing to WGS84 lon/lat."""
    return _TO_WGS.transform(e, n)


@dataclass(frozen=True)
class Frame:
    e0: float
    n0: float

    def to_local(self, e, n):
        """UTM to local (x, z)."""
        return np.asarray(e) - self.e0, -(np.asarray(n) - self.n0)

    def to_utm(self, x, z):
        """Local (x, z) to UTM."""
        return np.asarray(x) + self.e0, self.n0 - np.asarray(z)
