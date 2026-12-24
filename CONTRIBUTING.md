# Helping out

Help is welcome, with code, testing, or knowledge of real trains and the real line.

## Ways to help
- **Build something from the [roadmap](docs/roadmap.md).** Items marked *high* are the best place to start.
- **Try the game on Linux or Windows.** It has only been made and tried on macOS. Open an issue with what happened, also if everything worked.
- **Report a bug.** Say where on the line it happened, in which view, time of day and weather, and add a screenshot if you can.
- **Tell us what is not like the real thing.** This is a game and simplifies a lot, but better knowledge helps.

Open an issue before you start on something large, so that we can agree on how it should work, and so that two people do not build the same thing.

## Build and test
The [README](README.md) says how to run the game. Before you open a pull request, these should pass:

```sh
cargo test --release
cargo clippy --all-targets
cargo fmt --check
```

The landscape is built by a separate Python tool, which uses [uv](https://docs.astral.sh/uv/). You only need it to change the map data: see [tools/landscape](tools/landscape). Its tests run with `uv run pytest` in that folder.

## Pull requests
- **All changes go through a pull request into `main`,** from a branch of your own, with one feature or fix in each.
- **Larger features start with a plan** in `docs/plan-<name>.md`: what the player will see, the decisions, the steps, and what is left out. The plans already there show how.
- **Move the item to "Done" in the [roadmap](docs/roadmap.md)** in the last commit of a feature.
- **Add tests** for what can be tested without looking at it.
- **Add pictures from before and after** if something looks different. The game can take them itself:

  ```sh
  TRAIN_SIM_SHOT=out.png TRAIN_SIM_HEAD_S=1300 TRAIN_SIM_VIEW=chase cargo run --release
  ```

  All the settings for this are listed at the top of [src/devshot.rs](src/devshot.rs).
- **Mind the frame time** if you add much to draw. `TRAIN_SIM_BENCH=1` prints it instead of taking a picture. Compare with `main` on the same computer.

## What fits the game
- **Models, textures and sounds are generated in code.** Please do not add files for them without asking first. The map data in `assets/` is the exception.
- **Few dependencies.** Ask before adding one.
- **Only add code and data that you have the right to share.** Code is under the [MIT licence](LICENSE), and yours will be too. Code from others is credited in [THIRD_PARTY.md](THIRD_PARTY.md).
- **AI tools are fine,** as most of the game was written with one. You should still understand and have tried what you send.
