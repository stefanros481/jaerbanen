"""Heightmap handling in the local frame."""

from dataclasses import dataclass

import numpy as np

SEA_FLOOR = -3.0


@dataclass
class Grid:
    """Heights (rows, cols); cell (r, c) centre at local x = x0 + c * cell, z = z0 + r * cell.
    Row 0 is the northern (most negative z) edge."""

    h: np.ndarray
    x0: float
    z0: float
    cell: float

    def sample(self, x, z):
        """Bilinear height at local (x, z), clamped to the grid."""
        x = np.asarray(x, dtype=float)
        z = np.asarray(z, dtype=float)
        rows, cols = self.h.shape
        fc = np.clip((x - self.x0) / self.cell, 0, cols - 1.000001)
        fr = np.clip((z - self.z0) / self.cell, 0, rows - 1.000001)
        c, r = np.floor(fc).astype(int), np.floor(fr).astype(int)
        tc, tr = fc - c, fr - r
        h = self.h
        top = h[r, c] * (1 - tc) + h[r, c + 1] * tc
        bot = h[r + 1, c] * (1 - tc) + h[r + 1, c + 1] * tc
        return top * (1 - tr) + bot * tr

    def centres(self):
        rows, cols = self.h.shape
        xs = self.x0 + np.arange(cols) * self.cell
        zs = self.z0 + np.arange(rows) * self.cell
        return np.meshgrid(xs, zs)


def fill_sea(h: np.ndarray) -> np.ndarray:
    """Missing cells and cells at or below sea level become sea floor."""
    h = h.copy()
    h[np.isnan(h) | (h <= 0.05)] = SEA_FLOOR
    return h


def smoothstep(t):
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3 - 2 * t)


@dataclass
class Bed:
    """A dense line (x, z) with its chainage and heights. The ground is left untouched in the
    chainage ranges in `skip` (bridges)."""

    xz: np.ndarray
    s: np.ndarray
    y: np.ndarray
    skip: list[tuple[float, float]]


def _near(px: np.ndarray, pz: np.ndarray, beds: list[Bed], reach: float) -> np.ndarray:
    """Which points may be within `reach` of a line: those in a coarse cell around it."""
    size = 2 * reach
    keys = lambda x, z: np.floor(x / size).astype(np.int64) * 1_000_003 + np.floor(z / size).astype(np.int64)
    cells = []
    for bed in beds:
        # Close enough together that no cell on the way is left out.
        s = np.append(np.arange(bed.s[0], bed.s[-1], reach / 2), bed.s[-1])
        x, z = (np.interp(s, bed.s, bed.xz[:, k]) for k in (0, 1))
        cells += [keys(x + dx, z + dz) for dx in (-size, 0, size) for dz in (-size, 0, size)]
    return np.isin(keys(px, pz), np.concatenate(cells))


def _nearest(px: np.ndarray, pz: np.ndarray, bed: Bed, reach: float) -> tuple[np.ndarray, np.ndarray]:
    """Distance to the line and chainage of the nearest place on it, for every point within
    `reach` of it; the others get an infinite distance."""
    a, b = bed.xz[:-1], bed.xz[1:]
    ab = b - a
    abl = np.maximum((ab * ab).sum(1), 1e-12)
    best_d = np.full(px.shape, np.inf)
    best_s = np.zeros(px.shape)
    for k in range(0, len(a), 256):
        sa, sab, sl = a[k : k + 256], ab[k : k + 256], abl[k : k + 256]
        lo, hi = bed.xz[k : k + 257].min(0) - reach, bed.xz[k : k + 257].max(0) + reach
        here = np.nonzero((px >= lo[0]) & (px <= hi[0]) & (pz >= lo[1]) & (pz <= hi[1]))[0]
        if not len(here):
            continue
        dx = px[here, None] - sa[None, :, 0]
        dz = pz[here, None] - sa[None, :, 1]
        t = np.clip((dx * sab[None, :, 0] + dz * sab[None, :, 1]) / sl[None, :], 0, 1)
        qx = dx - t * sab[None, :, 0]
        qz = dz - t * sab[None, :, 1]
        d = np.hypot(qx, qz)
        j = np.argmin(d, axis=1)
        dj = d[np.arange(len(j)), j]
        better = dj < best_d[here]
        seg = k + j
        sj = bed.s[seg] + t[np.arange(len(j)), j] * (bed.s[seg + 1] - bed.s[seg])
        best_d[here[better]] = dj[better]
        best_s[here[better]] = sj[better]
    return best_d, best_s


def carve(grid: Grid, beds: list[Bed], inner: float, outer: float, bed_drop: float) -> Grid:
    """Flattens the ground to the trackbed within `inner` metres of a line and blends back to
    the natural ground by `outer` metres. Between two lines the nearer one decides."""
    xs, zs = grid.centres()
    h = grid.h.copy()
    # Coarse filter: cells in the box around the lines.
    lo = np.min([bed.xz.min(0) for bed in beds], axis=0) - outer
    hi = np.max([bed.xz.max(0) for bed in beds], axis=0) + outer
    cand = np.nonzero((xs >= lo[0]) & (xs <= hi[0]) & (zs >= lo[1]) & (zs <= hi[1]))
    near = _near(xs[cand], zs[cand], beds, outer)
    cand = (cand[0][near], cand[1][near])
    px, pz = xs[cand], zs[cand]
    natural = h[cand]
    best_d = np.full(px.shape, np.inf)
    level = natural.copy()
    for bed in beds:
        d, s = _nearest(px, pz, bed, outer)
        w = smoothstep((np.minimum(d, outer) - inner) / (outer - inner))
        ground = (np.interp(s, bed.s, bed.y) - bed_drop) * (1 - w) + natural * w
        for s0, s1 in bed.skip:
            ground = np.where((s >= s0) & (s <= s1), natural, ground)
        level = np.where((d < outer) & (d < best_d), ground, level)
        best_d = np.minimum(best_d, d)
    h[cand] = level
    return Grid(h, grid.x0, grid.z0, grid.cell)
