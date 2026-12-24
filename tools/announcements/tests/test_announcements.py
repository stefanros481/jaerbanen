import json

import numpy as np
import pytest

from announcements import build, voice


def test_another_file_with_the_name_of_the_voice_is_refused(tmp_path):
    (tmp_path / voice.NAME).write_bytes(b"an older voice")
    with pytest.raises(voice.WrongVoice):
        voice.fetch(tmp_path)


def test_silence_is_cut_and_loudness_evened_out():
    t = np.arange(build.RATE) / build.RATE
    tone = np.sin(2 * np.pi * 200 * t)
    quiet = np.zeros(build.RATE)
    clips = [build.tidy(np.concatenate([quiet, a * tone, quiet])) for a in (0.1, 0.8)]
    for clip in clips:
        assert len(clip) / build.RATE == pytest.approx(1 + 2 * build.MARGIN, abs=0.01)
        assert np.sqrt(np.mean(clip**2)) == pytest.approx(build.LOUDNESS, rel=0.01)
        assert np.abs(clip).max() <= build.PEAK
    assert np.allclose(*clips, atol=1e-6)


def test_a_silent_clip_is_refused():
    with pytest.raises(ValueError):
        build.tidy(np.zeros(1000))


def test_a_clip_survives_the_file(tmp_path):
    clip = np.linspace(-0.9, 0.9, 500)
    build.write(tmp_path / "a.wav", clip)
    assert np.allclose(build.read(tmp_path / "a.wav"), clip, atol=1e-4)


def test_every_station_has_a_phrase():
    track = build.OUT.parent / "stavanger_sandnes" / "track.json"
    stations = json.loads(track.read_text(encoding="utf-8"))["stations"]
    texts = build.phrases().values()
    for station in stations:
        assert f"Neste stasjon er {station['name']}." in texts


@pytest.mark.parametrize("name", build.phrases())
def test_the_finished_clips(name):
    path = build.OUT / f"{name}.wav"
    if not path.exists():
        pytest.skip("not built")
    clip = build.read(path)
    assert 0.5 < len(clip) / build.RATE < 3.5
    assert 0.08 < np.sqrt(np.mean(clip**2)) < 0.2
    assert np.abs(clip).max() <= build.PEAK + 0.001
