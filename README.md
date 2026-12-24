# Jærbanen

A train game named after Jærbanen, the railway south from Stavanger in Norway. Drive a passenger train between Stavanger, Sandnes and Bryne, on a landscape made from real map data. Stop at the platforms on time, watch the signals, and mind the slippery rails when it rains.

![The train at Paradis](docs/images/chase.jpg)
![From the cab in the rain](docs/images/cab.jpg)

Written in Rust with [Bevy](https://bevy.org). The models, textures and sounds are all generated in code. Most of it was written with the help of Claude Code; the plans are in [docs](docs), and what comes next is in the [roadmap](docs/roadmap.md).

## Run it

With [Rust](https://rustup.rs) installed:

```sh
cargo run --release
```

The first build takes a few minutes. Made and tried on macOS only. On Linux, Bevy needs [some packages](https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md) first.

## Keys

| Key | Does |
|---|---|
| W / S, or Up / Down | Throttle |
| Space | Brake |
| B | Emergency brake |
| R | Reverser |
| Q / E | Doors on the left / right |
| C | Change the view |
| Mouse drag, scroll | Look around, zoom |
| V | Wipers, in the cab |
| H / M | Horn / sound on and off |
| Backspace | Back to the last station; with Shift, restart the run |
| Esc | Pause |
| O | Settings, on the start screen and during a pause |

On the start screen, Left and Right choose the run, Up the time of day and Down the weather. Enter starts.

Settings and best results are saved in `~/Library/Application Support/jaerbanen` on macOS, and in `~/.local/share/jaerbanen` elsewhere.

## Help out

Help is welcome, also if you do not write code: trying the game on Linux or Windows is useful too. Pick something from the [roadmap](docs/roadmap.md), or open an [issue](https://github.com/stefanros481/jaerbanen/issues) with a bug or an idea. [CONTRIBUTING.md](CONTRIBUTING.md) says how to build, test and send changes.

## Licences

- **Code:** [MIT](LICENSE). One function comes from Bevy: see [THIRD_PARTY.md](THIRD_PARTY.md).
- **Map data in `assets/`:** not covered by the MIT licence.
  - `features.json` and `track.json` are derived from OpenStreetMap, (c) OpenStreetMap contributors, and are available under the [Open Database License (ODbL)](https://opendatacommons.org/licenses/odbl/1-0/).
  - `terrain.bin` and `terrain.json` are derived from Kartverket's terrain model, (c) Kartverket, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). They were resampled, and the railway from OpenStreetMap was carved into them.

The landscape is built by [tools/landscape](tools/landscape). This is a hobby project without ties to any railway company, and it is not a guide to the real line or its signals.
