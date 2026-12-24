"""Downloads with an on-disk cache: Overpass (OpenStreetMap) and Kartverket's DTM WCS."""

import hashlib
import json
import time
from pathlib import Path

import httpx
import numpy as np
import rasterio

CACHE = Path(__file__).resolve().parents[2] / ".cache"
USER_AGENT = "jaerbanen-landscape/0.1"
OVERPASS_URLS = (
    "https://overpass-api.de/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
)
WCS_URL = "https://wcs.geonorge.no/skwms1/wcs.hoyde-dtm-nhm-25832"
WCS_COVERAGE = "nhm_dtm_topo_25832"
TILE_PX = 500


def overpass(name: str, query: str) -> dict:
    """Runs an Overpass QL query, caching the JSON answer in `.cache/` for
    this very query."""
    CACHE.mkdir(exist_ok=True)
    path = CACHE / f"{name}_{hashlib.sha256(query.encode()).hexdigest()[:12]}.json"
    if path.exists():
        return json.loads(path.read_text())
    wait = 10
    for attempt in range(8):
        url = OVERPASS_URLS[attempt % len(OVERPASS_URLS)]
        try:
            r = httpx.post(url, data={"data": query}, headers={"User-Agent": USER_AGENT}, timeout=300)
        except httpx.TransportError:
            r = None
        if r is not None and r.status_code == 200 and r.text.lstrip().startswith("{"):
            path.write_text(r.text)
            return r.json()
        detail = f"{r.status_code} {r.text[:80]!r}" if r is not None else "connection error"
        print(f"overpass {name}: {url} -> {detail}, retrying in {wait}s", flush=True)
        time.sleep(wait)
        wait = min(wait * 2, 120)
    raise RuntimeError(f"Overpass query {name} kept failing")


def _wcs_tile(e0: float, n0: float, size_m: float, px: int) -> np.ndarray:
    path = CACHE / f"dtm_{int(e0)}_{int(n0)}_{int(size_m)}_{px}.tif"
    if not path.exists():
        params = {
            "service": "WCS",
            "request": "GetCoverage",
            "version": "1.0.0",
            "coverage": WCS_COVERAGE,
            "crs": "EPSG:25832",
            "bbox": f"{e0},{n0},{e0 + size_m},{n0 + size_m}",
            "width": px,
            "height": px,
            "format": "GeoTIFF",
        }
        r = httpx.get(WCS_URL, params=params, headers={"User-Agent": USER_AGENT}, timeout=300)
        r.raise_for_status()
        if not r.headers.get("content-type", "").startswith("image/tiff"):
            raise RuntimeError(f"WCS returned {r.headers.get('content-type')}: {r.text[:300]}")
        path.write_bytes(r.content)
    with rasterio.open(path, driver="GTiff") as src:
        a = src.read(1).astype(np.float32)
        if src.nodata is not None:
            a[a == src.nodata] = np.nan
    a[(a < -1000) | (a > 3000)] = np.nan
    return a


def dtm(e_min: float, n_min: float, cols: int, rows: int, cell: float) -> np.ndarray:
    """Elevation grid (rows, cols); row 0 is the northern edge, column 0 the western edge.
    Cell centres are at e_min + (c + 0.5) * cell, n_max - (r + 0.5) * cell."""
    CACHE.mkdir(exist_ok=True)
    out = np.full((rows, cols), np.nan, dtype=np.float32)
    n_max = n_min + rows * cell
    size_m = TILE_PX * cell
    for r0 in range(0, rows, TILE_PX):
        for c0 in range(0, cols, TILE_PX):
            tile = _wcs_tile(e_min + c0 * cell, n_max - (r0 + TILE_PX) * cell, size_m, TILE_PX)
            h = min(TILE_PX, rows - r0)
            w = min(TILE_PX, cols - c0)
            out[r0 : r0 + h, c0 : c0 + w] = tile[:h, :w]
    return out
