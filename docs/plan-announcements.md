# Plan: Station announcements

## Context
The doors chime and the panel shows the next station, but nobody speaks. After this, a Norwegian voice says that the doors are closing, and which station is next. `docs/plan-sound.md` and `docs/plan-passengers.md` both left this out.

The repository is prepared for a public release, so nothing may go in that we lack the right to publish. The licences therefore come first in this plan.

## Decisions
**You chose**
- Text-to-speech, in Norwegian.
- No licence infringements.

**Defaults I picked**
- **What is said:**

| When | Text |
|---|---|
| The doors start to close | "Dørene lukkes." |
| Under way from a station, or past a missed one | "Neste stasjon er Paradis." |
| The same, when the next stop is the last of the run | "Neste stasjon er Mariero. Dette er siste stasjon." |

- **Voice:** `no_NO-talesyntese-medium` for Piper, a male East Norwegian voice.
- **Finished clips in the repository.** The game does not contain a speech engine, and players download nothing extra.
- **Heard in all views,** more quietly outside the cab, like the warnings.
- **No new text on the screen.** The panel already shows `DOORS CLOSING` and the next station.
- **No new setting.** The volume and M apply to the voice too.

## Licences (checked 2026-12-24)
| Part | Licence | In the repository? |
|---|---|---|
| [Voice model](https://huggingface.co/rhasspy/piper-voices/blob/6b9cfaacb4fb2e02a9621227e3c1a48bec9710c3/no/no_NO/talesyntese/medium/MODEL_CARD), commit `6b9cfaac` | Collection marked MIT | No, fetched by the tool |
| Its Norwegian recordings, NST from Nasjonalbiblioteket | CC0, in the library's [archived record](https://web.archive.org/web/20231129194817/https://www.nb.no/sprakbanken/en/resource-catalogue/oai-nb-no-sbr-15/) | No |
| Its base voice, [rdh](https://github.com/r-dh/dutch-vl-tts), trained from scratch | CC0 | No |
| Piper 1.9.2 and the espeak-ng inside it | GPL 3 or later | No, only a dependency of the tool. The GPL covers the program, not the sound it makes |
| Our clips, texts and gong | Our own | Yes |

### Trap: older copies of the same voice
Until 13 November 2026 the file with this same name was fine-tuned from the "lessac" voice. This includes the `v1.0.0` tag and probably many mirrors. The [lessac recordings](https://www.cstr.ed.ac.uk/projects/blizzard/2013/lessac_blizzard2013/license.html) are licensed for research only, and the terms rule out developing speech synthesis products. The tool therefore accepts one file only, by commit and checksum:

- Commit: `6b9cfaacb4fb2e02a9621227e3c1a48bec9710c3`
- SHA-256: `f5f33d4e2a67cbef7cc5bab6d4b773a815e6a5cb02438509ea9b7493696f539f`

### Open point: the recordings have been withdrawn
The archived record from 2023 says CC0, but also that the recordings can no longer be downloaded, without a reason. Today they are not in the catalogue at all. CC0 cannot be revoked, so the copyright side looks sound. But CC0 does not cover other people's rights, such as the speaker's right to their own voice, and that could be the reason.

**So the clips are not pushed or merged until Språkbanken (sprakbanken@nb.no) has answered** two questions: why was sbr-15 withdrawn, and is there anything against publishing clips made with a voice trained on it? You send the mail; I can draft it. Until then the clips stay out of every commit, as they would otherwise remain in the history.

If the answer is no, or none comes:
1. **You record the eight clips yourself.** This is the safest of all, as no one else has rights in them.
2. **espeak-ng's own Norwegian voice.** It is calculated from rules rather than trained on a speaker, but sounds like a robot. Its files are to be checked first.

Only the files change, not the game. Not considered: Meta's MMS voices (non-commercial licence) and voice cloning such as Chatterbox (what it was trained on is unclear).

This is a careful check of the sources, not legal advice.

### Rules for the content
- The texts are ordinary phrases of our own. No recordings, jingles or slogans from Vy, Go-Ahead, SJ or Bane NOR, and no imitation of their voices.
- The gong is generated in `src/synth.rs`, with notes that do not copy a real operator's.

## How it works
### Tool (new `tools/announcements`, with uv)
- `phrases.json` lists each clip with its text, and a pronunciation where the voice gets a name wrong. Piper takes sounds directly in `[[ ]]`.
- `uv run python -m announcements build` fetches the voice to `.cache/`, checks the checksum, and stops if it differs. It runs Piper as a separate program, trims silence, evens out the loudness, and writes the files.
- **Result:** `assets/announcements/`, with eight mono WAV files (16 bit, 22,050 Hz; under 1 MB in all) and an `ATTRIBUTION.md`: `doors_closing`, `last_station`, and one `next_` file for each of the six stations.

### Game (new `src/announcements.rs`)
- **When to speak** is a pure function of the service before and after a frame, like `events` in `src/sound.rs`:
  - Phase becomes `Closing`: doors.
  - `Service::at` goes up by one and the phase is `Running`: next station. This covers both a departure and a missed station.
  - A restart, or going back to a station, says nothing and stops what is being said.
- **Queue:** one thing is said at a time. The next station comes about 3 s after the doors have closed, and after the gong. A new message replaces one that is out of date.
- **Doors:** "Dørene lukkes" starts as the existing chime fades, and must end within the 3 s the doors take.
- **Loading:** a small WAV reader for this one format gives samples to the existing `Clip`, so no new Rust dependency is needed. If a file is missing, the game runs without that message and writes one warning.

### Changes in existing files
| File | Change |
|---|---|
| `src/main.rs` | The plugin |
| `src/sound.rs` | Play the voice. Unlike other one-shots it follows M while it plays |
| `src/synth.rs` | The gong |
| `THIRD_PARTY.md`, `README.md` | Where the voice comes from. The README now says that all sounds are generated in code |
| `docs/roadmap.md` | Moved to Done in the last commit |

**Sound level:** the output is nearly full when the train is loud. While the voice speaks, the train's loops, the rain and the other train are turned down to make room, and the voice gives way to the horn.

## Commits
On a new branch `feat/announcements` from `main`. Each leaves the game playable, with tests, clippy and `cargo fmt --check` passing.
1. This plan.
2. The tool with its phrases and tests, without clips. **Then you listen to the clips**, above all "Jåttåvågen", "Gausel" and "Mariero".
3. The game side, silent without the clips.
4. The clips, the credits and the roadmap. **Only after the answer from Språkbanken**, or with one of the replacements.

## Verification
- **Tool tests:** a file with the wrong checksum is refused; each clip has the right format, is not silent and does not clip.
- **Game tests:**
  - A whole run in each direction, for all three sections, says each station once and in order, with "siste stasjon" only at the end.
  - A missed station leads to the right next one. Restart and Backspace stop the voice and say nothing wrong.
  - Every station in `track.json` has a phrase, so a longer line cannot be forgotten. The clips themselves are checked from commit 4.
  - A missing or damaged file does not stop the game.
  - `everything_at_once_does_not_overload_the_output` includes the voice.
- **Licence check before commit 4:** no model, recording or Piper file is tracked by git, and `ATTRIBUTION.md` names the commit and checksum.
- **By hand:** drive a run, pause and press M in mid-sentence, sound the horn over it, and change view.

## Risks
- **The voice may say names wrongly.** It is fixed with a pronunciation in `phrases.json`; if that is not enough, the name is recorded.
- **An East Norwegian voice on Jæren** is a matter of taste.
- **Paradis is only 1.3 km from Stavanger,** so the message must be over well before the platform. A test covers this at full speed.

## Not included
Announcements on approach or about which side to leave on, delays, English, messages on the platforms, and a separate volume for the voice.

## Built so far: results and what differs from the plan
- **The clips exist only on the machine that built them.** `assets/announcements/.gitignore` keeps them, and the file with the credits, out of git until the open point is settled. Without them the game is silent and logs one warning.
- **The voice does not give way to the horn.** The train's own loops are halved while it speaks, and rain, wiper and the other train fill only what is left, so there is room for both.
- **The volume follows the settings and M** in mid-sentence.
- **Lengths:** the doors take 0.9 s to announce, and a station 1.3 to 1.8 s after a gong of 1.5 s.
- **Not checked:** how the voice, the names and the gong sound, and pausing in mid-sentence.
