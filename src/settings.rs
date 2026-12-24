//! The settings and their menu, and what was chosen last on the start screen. Both are kept in
//! a small file between games. See `docs/plan-settings.md`.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode};
use serde::{Deserialize, Deserializer, Serialize};

use crate::conditions::{Conditions, TimeOfDay, Weather};
use crate::devshot;
use crate::pause::{Paused, read_pause};
use crate::saved;
use crate::service::{Phase, Section, Service, update_service};

const VERSION: u32 = 1;
/// Lowest, highest and step (%).
const VOLUME: (u32, u32, u32) = (0, 100, 10);
const MOUSE_SPEED: (u32, u32, u32) = (50, 200, 25);

/// How the picture is drawn. Fast is without shadows of the sun and without smooth edges, which
/// together save the most time; coarser shadows or textures save next to nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Picture {
    #[default]
    High,
    Fast,
}

/// What is in the file. The names of the fields and of their choices are those in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    version: u32,
    volume: u32,
    full_screen: bool,
    mouse_speed: u32,
    mouse_swapped: bool,
    picture: Picture,
    #[serde(deserialize_with = "known_section")]
    section: Section,
    time: TimeOfDay,
    weather: Weather,
}

/// The usual run for one that this game does not know, perhaps from a newer one. The other
/// settings must not be lost for that.
fn known_section<'de, D: Deserializer<'de>>(from: D) -> Result<Section, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(Section::deserialize(value).unwrap_or_default())
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            version: VERSION,
            volume: 100,
            full_screen: false,
            mouse_speed: 100,
            mouse_swapped: false,
            picture: Picture::High,
            section: Section::default(),
            time: TimeOfDay::default(),
            weather: Weather::default(),
        }
    }
}

#[derive(Resource, Debug, Default)]
pub struct Settings {
    /// Where they are saved, if they can be.
    path: Option<PathBuf>,
    now: Saved,
}

impl Settings {
    /// Those of this user. Screenshots neither read nor change them.
    pub fn of_user() -> Self {
        if devshot::requested() {
            return Self::default();
        }
        saved::path("settings.json").map_or_else(default, Self::load)
    }

    fn load(path: PathBuf) -> Self {
        let (saved, path) = saved::load(path, |s: &Saved| s.version == VERSION);
        let mut now = saved.unwrap_or_default();
        now.volume = nearest(now.volume, VOLUME);
        now.mouse_speed = nearest(now.mouse_speed, MOUSE_SPEED);
        Self { path, now }
    }

    /// Changes something, and saves it if it is now different.
    fn change(&mut self, change: impl FnOnce(&mut Saved)) {
        let before = self.now.clone();
        change(&mut self.now);
        if self.now != before
            && let Some(path) = &self.path
            && let Err(e) = saved::save(path, &self.now)
        {
            warn!("could not save the settings: {e}");
        }
    }

    /// Share of the full volume. Squared, as hearing is not linear.
    pub fn loudness(&self) -> f32 {
        (self.now.volume as f32 / 100.0).powi(2)
    }

    pub fn window_mode(&self) -> WindowMode {
        if self.now.full_screen {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        } else {
            WindowMode::Windowed
        }
    }

    /// What the motion of the mouse is multiplied with, across and up.
    pub fn mouse(&self) -> Vec2 {
        let speed = self.now.mouse_speed as f32 / 100.0;
        Vec2::new(
            speed,
            if self.now.mouse_swapped {
                -speed
            } else {
                speed
            },
        )
    }

    pub fn picture(&self) -> Picture {
        self.now.picture
    }

    /// For screenshots, as these settings are never saved.
    pub fn for_shot(picture: Picture, section: Section) -> Self {
        let mut settings = Self::default();
        (settings.now.picture, settings.now.section) = (picture, section);
        settings
    }

    /// The run that was started last. It may not be offered on this route.
    pub fn section(&self) -> Section {
        self.now.section
    }

    pub fn conditions(&self) -> Conditions {
        Conditions {
            time: self.now.time,
            weather: self.now.weather,
        }
    }
}

fn nearest(value: u32, (low, high, step): (u32, u32, u32)) -> u32 {
    (value.clamp(low, high) + step / 2) / step * step
}

fn stepped(value: u32, up: bool, (low, high, step): (u32, u32, u32)) -> u32 {
    if up {
        (value + step).min(high)
    } else {
        value.saturating_sub(step).max(low)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Volume,
    FullScreen,
    MouseSpeed,
    MouseSwapped,
    Picture,
}

const LINES: [Line; 5] = [
    Line::Volume,
    Line::FullScreen,
    Line::MouseSpeed,
    Line::MouseSwapped,
    Line::Picture,
];

impl Line {
    fn label(self) -> &'static str {
        match self {
            Line::Volume => "Volume",
            Line::FullScreen => "Full screen",
            Line::MouseSpeed => "Mouse speed",
            Line::MouseSwapped => "Mouse up and down",
            Line::Picture => "Picture",
        }
    }

    fn value(self, s: &Saved) -> String {
        let word = |on, yes: &str, no: &str| if on { yes } else { no }.to_string();
        match self {
            Line::Volume => format!("{}%", s.volume),
            Line::FullScreen => word(s.full_screen, "on", "off"),
            Line::MouseSpeed => format!("{}%", s.mouse_speed),
            Line::MouseSwapped => word(s.mouse_swapped, "swapped", "normal"),
            Line::Picture => word(s.picture == Picture::High, "high", "fast"),
        }
    }

    /// One step to the right (`up`) or left. It stops at the ends.
    fn step(self, s: &mut Saved, up: bool) {
        match self {
            Line::Volume => s.volume = stepped(s.volume, up, VOLUME),
            Line::FullScreen => s.full_screen = up,
            Line::MouseSpeed => s.mouse_speed = stepped(s.mouse_speed, up, MOUSE_SPEED),
            Line::MouseSwapped => s.mouse_swapped = up,
            Line::Picture => s.picture = if up { Picture::High } else { Picture::Fast },
        }
    }

    fn can_step(self, s: &Saved, up: bool) -> bool {
        let mut after = s.clone();
        self.step(&mut after, up);
        after != *s
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    pub open: bool,
    /// The keys of this frame were for the menu, also when it has just closed.
    pub took_keys: bool,
    line: usize,
}

impl Menu {
    pub fn opened() -> Self {
        Self {
            open: true,
            took_keys: true,
            line: 0,
        }
    }
}

/// Run condition of everything that reads the keys of the game.
pub fn keys_are_free(menu: Res<Menu>) -> bool {
    !menu.took_keys
}

/// O opens the menu on the start screen and during a pause. Has to run before all other
/// systems that read keys.
pub fn read_menu(
    keys: Res<ButtonInput<KeyCode>>,
    service: Option<Res<Service>>,
    paused: Res<Paused>,
    mut menu: ResMut<Menu>,
    mut settings: ResMut<Settings>,
) {
    menu.took_keys = menu.open;
    let toggle = keys.just_pressed(KeyCode::KeyO);
    if !menu.open {
        let briefing = service.is_some_and(|s| s.phase == Phase::Briefing);
        if toggle && (paused.0 || briefing) {
            *menu = Menu::opened();
        }
        return;
    }
    if toggle || keys.any_just_pressed([KeyCode::Escape, KeyCode::Enter, KeyCode::NumpadEnter]) {
        menu.open = false;
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        menu.line = menu.line.saturating_sub(1);
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        menu.line = (menu.line + 1).min(LINES.len() - 1);
    }
    for (key, up) in [(KeyCode::ArrowLeft, false), (KeyCode::ArrowRight, true)] {
        if keys.just_pressed(key) {
            settings.change(|s| LINES[menu.line].step(s, up));
        }
    }
}

/// Keeps the run and the conditions for the next game when a leg is started from the start
/// screen.
fn remember_start(
    service: Res<Service>,
    conditions: Res<Conditions>,
    mut was_briefing: Local<bool>,
    mut settings: ResMut<Settings>,
) {
    let briefing = service.phase == Phase::Briefing;
    let kept = settings.section() == service.section && settings.conditions() == *conditions;
    if *was_briefing && !briefing && !kept {
        settings.change(|s| {
            (s.section, s.time, s.weather) = (service.section, conditions.time, conditions.weather);
        });
    }
    *was_briefing = briefing;
}

fn set_window(settings: Res<Settings>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    for mut window in &mut windows {
        if window.mode != settings.window_mode() {
            window.mode = settings.window_mode();
        }
    }
}

fn menu_text(settings: &Saved, line: usize) -> String {
    let mut out = String::from("SETTINGS\n\n");
    for (i, l) in LINES.into_iter().enumerate() {
        let chosen = i == line;
        let mark = |shown: bool, sign| if shown { sign } else { ' ' };
        out += &format!(
            "{} {:<19}{} {:^7} {}\n",
            mark(chosen, '*'),
            l.label(),
            mark(chosen && l.can_step(settings, false), '<'),
            l.value(settings),
            mark(chosen && l.can_step(settings, true), '>'),
        );
    }
    out + "\nUp, Down: choose   Left, Right: change\nEsc, Enter: back"
}

#[derive(Component)]
struct Panel;

#[derive(Component)]
struct PanelText;

fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((
            Panel,
            Visibility::Hidden,
            GlobalZIndex(2),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
        ))
        .with_child((
            PanelText,
            Node {
                padding: UiRect::axes(Val::Px(28.0), Val::Px(20.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.9)),
            Text::new(""),
            TextFont::from_font_size(24.0),
            TextColor(Color::WHITE),
        ));
}

fn show_panel(
    menu: Res<Menu>,
    settings: Res<Settings>,
    mut panel: Single<&mut Visibility, With<Panel>>,
    mut text: Single<&mut Text, With<PanelText>>,
) {
    panel.set_if_neq(if menu.open {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if menu.open {
        text.set_if_neq(Text(menu_text(&settings.now, menu.line)));
    }
}

/// The settings themselves are inserted by `main`, as the first run depends on them.
pub fn plugin(app: &mut App) {
    app.init_resource::<Menu>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                read_menu.before(read_pause),
                show_panel.after(read_menu),
                set_window
                    .after(read_menu)
                    .run_if(resource_changed::<Settings>),
                remember_start
                    .after(update_service)
                    .run_if(resource_exists::<Service>),
            ),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::test_util::folder;

    #[test]
    fn every_line_stops_at_its_ends() {
        for line in LINES {
            let mut s = Saved::default();
            for up in [false, true] {
                for _ in 0..30 {
                    line.step(&mut s, up);
                }
                assert!(!line.can_step(&s, up) && line.can_step(&s, !up), "{line:?}");
                let mut same = s.clone();
                (same.volume, same.mouse_speed) = (
                    nearest(s.volume, VOLUME),
                    nearest(s.mouse_speed, MOUSE_SPEED),
                );
                assert_eq!(same, s);
            }
        }
    }

    #[test]
    fn the_text_lines_up() {
        let mut s = Saved::default();
        for _ in 0..12 {
            for line in 0..LINES.len() {
                let text = menu_text(&s, line);
                assert!(text.is_ascii());
                let rows: Vec<_> = text.lines().skip(2).take(LINES.len()).collect();
                assert!(rows.iter().all(|r| r.len() == rows[0].len()), "{text}");
                assert_eq!(rows.iter().position(|r| r.starts_with('*')), Some(line));
            }
            LINES.iter().for_each(|l| l.step(&mut s, false));
        }
    }

    #[test]
    fn volume_goes_from_silent_to_as_loud_as_ever() {
        let mut settings = Settings::default();
        assert_eq!(settings.loudness(), 1.0);
        let mut last = 1.0;
        for _ in 0..10 {
            settings.change(|s| Line::Volume.step(s, false));
            assert!(settings.loudness() < last);
            last = settings.loudness();
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn settings_come_back_from_the_file() {
        let dir = folder("settings");
        let path = dir.join("new/settings.json");
        let mut settings = Settings::load(path.clone());
        assert_eq!(settings.now, Saved::default());
        settings.change(|_| ());
        assert!(!path.exists(), "nothing has changed");
        settings.change(|s| {
            LINES.iter().for_each(|l| l.step(s, true));
            s.volume = 30;
            s.picture = Picture::Fast;
            (s.section, s.time, s.weather) = (Section::South, TimeOfDay::Dusk, Weather::Fog);
        });
        let again = Settings::load(path.clone());
        assert_eq!(again.now, settings.now);
        assert_eq!(again.section(), Section::South);
        // What is missing is as it was at first, and numbers are brought into their range.
        std::fs::write(
            &path,
            r#"{"version": 1, "volume": 4000, "mouse_speed": 3, "weather": "Rain"}"#,
        )
        .unwrap();
        let want = Saved {
            mouse_speed: 50,
            weather: Weather::Rain,
            ..default()
        };
        assert_eq!(Settings::load(path).now, want);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_run_is_remembered_and_an_unknown_one_costs_no_other_setting() {
        let dir = folder("runs-settings");
        let path = dir.join("settings.json");
        let section = |name: &str| {
            let text = format!(r#"{{"version": 1, "volume": 30, "section": {name}}}"#);
            std::fs::write(&path, text).unwrap();
            let settings = Settings::load(path.clone());
            assert_eq!(settings.now.volume, 30, "{name}");
            assert!(path.exists(), "{name} was put aside");
            settings.section()
        };
        for (name, want) in [
            (r#""North""#, Section::North),
            (r#""South""#, Section::South),
            (r#""Whole""#, Section::Whole),
            (r#""Far""#, Section::Far),
            (r#""Full""#, Section::Full),
            (r#""Egersund""#, Section::Whole),
            ("null", Section::Whole),
            ("7", Section::Whole),
        ] {
            assert_eq!(section(name), want);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_bad_file_does_not_stop_the_game() {
        let dir = folder("bad-settings");
        let path = dir.join("settings.json");
        for text in ["", "[1", r#"{"version": 2}"#, r#"{"weather": "Hail"}"#] {
            std::fs::write(&path, text).unwrap();
            let mut settings = Settings::load(path.clone());
            assert_eq!(settings.now, Saved::default(), "{text}");
            let aside = std::fs::read_to_string(dir.join("settings.json.bad")).unwrap();
            assert_eq!(aside, text);
            settings.change(|s| s.volume = 50);
            assert_eq!(Settings::load(path.clone()).now.volume, 50);
        }
        // A folder can be neither read nor written, and is left alone.
        let mut settings = Settings::load(dir.clone());
        settings.change(|s| s.volume = 50);
        assert!(settings.path.is_none() && settings.now.volume == 50 && dir.exists());
        // A file where the folder should be.
        std::fs::write(dir.join("file"), "").unwrap();
        settings.path = Some(dir.join("file/settings.json"));
        settings.change(|s| s.volume = 60);
        assert_eq!(settings.now.volume, 60);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_mouse_turns_the_view_as_set() {
        use crate::camera::{CameraRig, CameraView, read_camera_input};
        use bevy::ecs::system::RunSystemOnce;
        use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
        // What a drag changes, in one view.
        let turned = |view: CameraView, settings: Settings| {
            let mut world = World::new();
            let mut rig = CameraRig::default();
            while rig.view != view {
                rig.cycle_view();
            }
            let before = rig.angles();
            world.insert_resource(rig);
            world.insert_resource(settings);
            world.init_resource::<Time>();
            world.init_resource::<ButtonInput<KeyCode>>();
            let mut mouse = ButtonInput::<MouseButton>::default();
            mouse.press(MouseButton::Left);
            world.insert_resource(mouse);
            world.insert_resource(AccumulatedMouseMotion {
                delta: Vec2::new(10.0, 6.0),
            });
            world.init_resource::<AccumulatedMouseScroll>();
            world.run_system_once(read_camera_input).unwrap();
            world.resource::<CameraRig>().angles() - before
        };
        for view in [CameraView::Chase, CameraView::Cab, CameraView::Orbit] {
            let usual = turned(view, Settings::default());
            assert!(usual.x != 0.0 && usual.y != 0.0);
            let mut settings = Settings::default();
            settings.change(|s| (s.mouse_speed, s.mouse_swapped) = (200, true));
            let changed = turned(view, settings);
            assert!(changed.distance(usual * Vec2::new(2.0, -2.0)) < 1e-5);
        }
    }

    #[test]
    fn full_screen_reaches_the_window() {
        let mut app = App::new();
        app.init_resource::<Settings>()
            .add_systems(Update, set_window);
        let id = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        for on in [true, false] {
            let mut settings = app.world_mut().resource_mut::<Settings>();
            settings.change(|s| s.full_screen = on);
            app.update();
            let mode = app.world().get::<Window>(id).unwrap().mode;
            assert_eq!(mode != WindowMode::Windowed, on);
        }
    }
}
