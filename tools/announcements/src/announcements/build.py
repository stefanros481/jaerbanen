"""Speaks the phrases and writes them as the clips of the game."""

import json
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np

from .voice import COMMIT, NAME, SHA256, fetch

TOOL = Path(__file__).parents[2]
OUT = TOOL.parents[1] / "assets" / "announcements"
RATE = 22_050
PEAK = 0.9
# Loudness (RMS of the clip) that all of them get, if the loudest sample allows it.
LOUDNESS = 0.16
# Quieter than this share of the loudest sample is silence.
SILENCE = 0.02
# Kept on both sides of the speech, and faded (s).
MARGIN = 0.04

ATTRIBUTION = f"""# The voice of the announcements

The clips were made with text-to-speech by `tools/announcements`.

- Voice: `no_NO-talesyntese-medium` from https://huggingface.co/rhasspy/piper-voices
  (collection under the MIT licence), commit `{COMMIT}`, SHA-256 `{SHA256[NAME]}`
- Trained on "NST Norwegian Speech Synthesis (22 kHz)" from Nasjonalbiblioteket (CC0), starting
  from the voice rdh, https://github.com/r-dh/dutch-vl-tts (CC0)
- Program: Piper, https://github.com/OHF-Voice/piper1-gpl (GPL 3 or later), not part of the game
"""


def phrases() -> dict[str, str]:
    return json.loads((TOOL / "phrases.json").read_text(encoding="utf-8"))


def tidy(speech: np.ndarray) -> np.ndarray:
    """Without silence at the ends, and as loud as the other clips."""
    peak = np.abs(speech).max(initial=0.0)
    if peak < 0.01:
        raise ValueError("the clip is silent")
    loud = np.flatnonzero(np.abs(speech) > SILENCE * peak)
    edge = round(MARGIN * RATE)
    clip = np.pad(speech, edge)[loud[0] : loud[-1] + 2 * edge + 1].copy()
    ramp = np.linspace(0.0, 1.0, edge)
    clip[:edge] *= ramp
    clip[-edge:] *= ramp[::-1]
    rms = np.sqrt(np.mean(clip**2))
    return clip * min(LOUDNESS / rms, PEAK / np.abs(clip).max())


def read(path: Path) -> np.ndarray:
    with wave.open(str(path)) as w:
        if (w.getnchannels(), w.getsampwidth(), w.getframerate()) != (1, 2, RATE):
            raise ValueError(f"{path}: not 16-bit mono at {RATE} Hz")
        return np.frombuffer(w.readframes(w.getnframes()), "<i2") / 32768.0


def write(path: Path, clip: np.ndarray) -> None:
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes((clip * 32767.0).round().astype("<i2").tobytes())


def speak(model: Path, text: str) -> np.ndarray:
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "speech.wav"
        command = [sys.executable, "-m", "piper_tts", "-m", str(model), "-f", str(out)]
        subprocess.run(command, input=text, text=True, encoding="utf-8", check=True)
        return read(out)


def build() -> None:
    model = fetch(TOOL / ".cache")
    OUT.mkdir(parents=True, exist_ok=True)
    for name, text in phrases().items():
        clip = tidy(speak(model, text))
        write(OUT / f"{name}.wav", clip)
        print(f"{name}: {len(clip) / RATE:.2f} s")
    (OUT / "ATTRIBUTION.md").write_text(ATTRIBUTION, encoding="utf-8")
