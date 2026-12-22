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


def carve(grid: Grid, dense_xz: np.ndarray, dense_s: np.ndarray, dense_y: np.ndarray,
          skip: list[tuple[float, float]], inner: float, outer: float, bed_drop: float) -> Grid:
    """Flattens the ground to the trackbed within `inner` metres of the centreline and blends
    back to the natural ground by `outer` metres. Chainage ranges in `skip` (bridges,
    tunnels) are left untouched."""
    xs, zs = grid.centres()
    h = grid.h.copy()
    # Coarse filter: cells within `outer` of any dense point (dense spacing << cell size).
    lo = dense_xz.min(0) - outer
    hi = dense_xz.max(0) + outer
    cand = np.nonzero((xs >= lo[0]) & (xs <= hi[0]) & (zs >= lo[1]) & (zs <= hi[1]))
    px, pz = xs[cand], zs[cand]
    a, b = dense_xz[:-1], dense_xz[1:]
    ab = b - a
    abl = np.maximum((ab * ab).sum(1), 1e-12)
    best_d = np.full(px.shape, np.inf)
    best_s = np.zeros(px.shape)
    for k in range(0, len(a), 256):
        sa, sab, sl = a[k : k + 256], ab[k : k + 256], abl[k : k + 256]
        dx = px[:, None] - sa[None, :, 0]
        dz = pz[:, None] - sa[None, :, 1]
        t = np.clip((dx * sab[None, :, 0] + dz * sab[None, :, 1]) / sl[None, :], 0, 1)
        qx = dx - t * sab[None, :, 0]
        qz = dz - t * sab[None, :, 1]
        d = np.hypot(qx, qz)
        j = np.argmin(d, axis=1)
        dj = d[np.arange(len(j)), j]
        better = dj < best_d
        seg = k + j
        sj = dense_s[seg] + t[np.arange(len(j)), j] * (dense_s[seg + 1] - dense_s[seg])
        best_d = np.where(better, dj, best_d)
        best_s = np.where(better, sj, best_s)
    near = best_d < outer
    for s0, s1 in skip:
        near &= ~((best_s >= s0) & (best_s <= s1))
    bed = np.interp(best_s, dense_s, dense_y) - bed_drop
    w = smoothstep((best_d - inner) / (outer - inner))
    natural = h[cand]
    h[cand] = np.where(near, bed * (1 - w) + natural * w, natural)
    return Grid(h, grid.x0, grid.z0, grid.cell)
