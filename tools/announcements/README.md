# announcements

Makes the Norwegian announcements of the game in `assets/announcements/` with
[Piper](https://github.com/OHF-Voice/piper1-gpl).

```sh
uv run python -m announcements build   # fetch the voice (cached in .cache/) and write the clips
uv run pytest                          # tests; the clips are checked if they are there
```

- `phrases.json` holds the texts. Where the voice says a name wrongly, put its sounds in the text
  as espeak-ng phonemes, in `[[ ]]`.
- The voice is accepted only with the checksum in `voice.py`. Older files with the same name were
  made from recordings licensed for research only: see `docs/plan-announcements.md`.
- Piper varies its speech a little, so each build sounds slightly different.
- Piper is under the GPL. It runs as a separate program and is not part of the game.
