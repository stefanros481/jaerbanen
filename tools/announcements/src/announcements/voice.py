"""Fetches the one version of the voice that may be used."""

import hashlib
from pathlib import Path

import httpx

COMMIT = "6b9cfaacb4fb2e02a9621227e3c1a48bec9710c3"
NAME = "no_NO-talesyntese-medium.onnx"
URL = (
    f"https://huggingface.co/rhasspy/piper-voices/resolve/{COMMIT}"
    "/no/no_NO/talesyntese/medium/"
)
# Files with the same names from before this commit were fine-tuned from the "lessac" voice,
# whose recordings are licensed for research only. They must never be used.
SHA256 = {
    NAME: "f5f33d4e2a67cbef7cc5bab6d4b773a815e6a5cb02438509ea9b7493696f539f",
    f"{NAME}.json": "48a75caac2cd2515e85aa4bc3fbf6c2c5f3b663b811291ca0a71628a51b05865",
}
ATTEMPTS = 20


class WrongVoice(Exception):
    pass


def check(path: Path, sha256: str) -> None:
    with path.open("rb") as f:
        found = hashlib.file_digest(f, "sha256").hexdigest()
    if found != sha256:
        raise WrongVoice(f"{path} is not the voice that may be used: its SHA-256 is {found}")


def download(url: str, path: Path) -> None:
    """Goes on where it stopped when the connection fails."""
    part = path.with_name(path.name + ".part")
    part.unlink(missing_ok=True)
    for attempt in range(ATTEMPTS):
        have = part.stat().st_size if part.exists() else 0
        headers = {"Range": f"bytes={have}-"} if have else {}
        try:
            with httpx.stream("GET", url, headers=headers, follow_redirects=True) as r:
                r.raise_for_status()
                with part.open("ab" if r.status_code == 206 else "wb") as f:
                    for chunk in r.iter_bytes():
                        f.write(chunk)
            part.replace(path)
            return
        except httpx.TransportError as e:
            print(f"{path.name}: {e!r}, attempt {attempt + 1} of {ATTEMPTS}")
    raise SystemExit(f"could not fetch {url}")


def fetch(cache: Path) -> Path:
    cache.mkdir(parents=True, exist_ok=True)
    for name, sha256 in SHA256.items():
        path = cache / name
        if not path.exists():
            print(f"fetching {name}")
            download(URL + name, path)
        check(path, sha256)
    return cache / NAME
