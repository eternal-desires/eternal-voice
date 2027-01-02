//! Everything Eternal Voice remembers, and the messages the window and the background app exchange.

use crate::audio::devices::KnownDevice;
use crate::audio::engine::Info;
use crate::keys::Bind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub boards: Vec<Board>,
    pub active: u64,
    pub settings: Settings,
    pub profiles: Vec<Profile>,
    /// Deleted things, kept until the next start so that deleting can be undone.
    pub trash: Vec<Trashed>,
    pub next_id: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub id: u64,
    pub name: String,
    /// Index into the window's list of pad colours.
    #[serde(default)]
    pub color: u8,
    #[serde(default)]
    pub bind: Option<Bind>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: u64,
    pub name: String,
    /// File name inside the sounds folder.
    pub file: String,
    /// Length at 48 kHz.
    pub frames: usize,
    pub peaks: Vec<u8>,
    /// Gain that evens out its loudness.
    #[serde(default = "one")]
    pub level: f32,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub bind: Option<Bind>,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub looping: bool,
    /// Stops everything else when it starts.
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub heard_by: HeardBy,
    /// Where it starts and ends, as fractions of its length.
    #[serde(default)]
    pub from: f32,
    #[serde(default = "one")]
    pub to: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Pressing again starts over.
    #[default]
    Restart,
    /// Pressing again stops it.
    Toggle,
    /// Plays only while the key is down.
    Hold,
    /// Pressing again plays another copy on top.
    Overlap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeardBy {
    #[default]
    Everyone,
    OnlyMe,
    OnlyOthers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    /// Black, for OLED screens, with white text and highlights.
    Oled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Device ids. `None` picks one automatically.
    pub mic: Option<String>,
    pub cable: Option<String>,
    pub monitor: Option<String>,
    pub mic_volume: f32,
    /// How loud sounds are for other people.
    pub out_volume: f32,
    /// How loud sounds are in the user's own headphones.
    pub monitor_volume: f32,
    pub mic_muted: bool,
    #[serde(flatten)]
    pub noise: Noise,
    pub hear_mic: bool,
    pub always_on: bool,
    pub even_loudness: bool,
    pub binds_on: bool,
    /// Sound keybinds work for every board, not only the selected one.
    pub binds_everywhere: bool,
    pub stop_all: Option<Bind>,
    pub mute_mic: Option<Bind>,
    pub theme: Theme,
    /// Looks for updates and installs them without being asked.
    pub auto_update: bool,
    /// Which of the icon's styles the window and the tray show.
    pub icon: u8,
    /// A colour from the window's list that replaces the theme's own highlight colour.
    pub accent: Option<u8>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mic: None,
            cable: None,
            monitor: None,
            mic_volume: 1.0,
            out_volume: 1.0,
            monitor_volume: 0.7,
            mic_muted: false,
            noise: Noise::default(),
            hear_mic: false,
            always_on: false,
            even_loudness: true,
            binds_on: true,
            binds_everywhere: false,
            stop_all: None,
            mute_mic: None,
            theme: Theme::System,
            auto_update: true,
            icon: 0,
            accent: None,
        }
    }
}

/// What happens to noise in the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Noise {
    /// Takes background noise out of the microphone.
    #[serde(rename = "noise_reduction")]
    pub reduction: bool,
    /// How much of it to take out, in percent.
    #[serde(rename = "noise_strength")]
    pub strength: f32,
    /// Silences the microphone below `gate_level` dB.
    #[serde(rename = "noise_gate")]
    pub gate: bool,
    pub gate_level: f32,
}

impl Default for Noise {
    fn default() -> Self {
        Self { reduction: false, strength: 100.0, gate: false, gate_level: denoise::gate::DEFAULT_THRESHOLD_DB }
    }
}

impl Noise {
    pub fn tidy(&mut self) {
        self.strength = self.strength.clamp(STRENGTH_LOWEST, 100.0);
        self.gate_level = self.gate_level.clamp(GATE_LOWEST, 0.0);
    }
}

/// What takes the place of the normal devices and noise settings while an app is open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: u64,
    pub name: String,
    /// The app's file name, such as "game.exe".
    pub app: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// `None` keeps the normal one.
    #[serde(default)]
    pub mic: Option<KnownDevice>,
    #[serde(default)]
    pub monitor: Option<KnownDevice>,
    #[serde(flatten)]
    pub noise: Noise,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Trashed {
    Sound { board: u64, index: usize, sound: Sound },
    Board { index: usize, board: Board },
    /// Stays out of the file, because a version from before profiles couldn't read it any more.
    Profile { index: usize, profile: Profile },
}

impl Default for Config {
    fn default() -> Self {
        let board = Board { id: 1, name: "My sounds".into(), color: 0, bind: None, sounds: vec![] };
        Self {
            boards: vec![board],
            active: 1,
            settings: Settings::default(),
            profiles: vec![],
            trash: vec![],
            next_id: 2,
        }
    }
}

impl Config {
    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn board(&self, id: u64) -> Option<&Board> {
        self.boards.iter().find(|b| b.id == id)
    }

    pub fn board_mut(&mut self, id: u64) -> Option<&mut Board> {
        self.boards.iter_mut().find(|b| b.id == id)
    }

    pub fn sound(&self, id: u64) -> Option<&Sound> {
        self.boards.iter().flat_map(|b| &b.sounds).find(|s| s.id == id)
    }

    pub fn sound_mut(&mut self, id: u64) -> Option<&mut Sound> {
        self.boards.iter_mut().flat_map(|b| &mut b.sounds).find(|s| s.id == id)
    }

    /// Repairs anything a hand-edited or damaged file could have got wrong.
    pub fn tidy(&mut self) {
        if self.boards.is_empty() {
            self.boards = Config::default().boards;
        }
        if self.board(self.active).is_none() {
            self.active = self.boards[0].id;
        }
        let used = self.boards.iter().flat_map(|b| b.sounds.iter().map(|s| s.id).chain([b.id]));
        let used = used.chain(self.profiles.iter().map(|p| p.id));
        self.next_id = self.next_id.max(used.max().unwrap_or(0) + 1);
        for s in self.boards.iter_mut().flat_map(|b| &mut b.sounds) {
            s.tidy();
        }
        self.settings.noise.tidy();
        for p in &mut self.profiles {
            p.noise.tidy();
        }
    }
}

impl Sound {
    pub fn tidy(&mut self) {
        self.volume = self.volume.clamp(0.0, MAX_VOLUME);
        self.from = self.from.clamp(0.0, 0.99);
        self.to = self.to.clamp(self.from + 0.001, 1.0);
    }

    pub fn seconds(&self) -> f32 {
        self.frames as f32 / crate::audio::stream::RATE as f32
    }
}

pub const MAX_VOLUME: f32 = 1.5;

/// The lowest noise gate level that can be set, in dB.
pub const GATE_LOWEST: f32 = -60.0;

/// The lowest noise reduction strength that can be set, in percent.
pub const STRENGTH_LOWEST: f32 = 10.0;

/// Ears judge loudness in ratios, so a squared slider feels even from end to end.
pub fn gain(volume: f32) -> f32 {
    volume * volume
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindTarget {
    Sound(u64),
    Board(u64),
    StopAll,
    MuteMic,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Command {
    /// A pad was pressed. `Release` follows, and matters only in hold mode.
    Press(u64),
    Release(u64),
    /// Plays a sound by name, for shortcuts and Stream Deck buttons.
    PlayNamed(String),
    Stop(u64),
    StopAll,
    AddBoard,
    EditBoard { id: u64, name: String, color: u8 },
    DeleteBoard(u64),
    MoveBoard { id: u64, to: usize },
    SelectBoard(u64),
    Import { board: u64, paths: Vec<std::path::PathBuf> },
    EditSound(Sound),
    DeleteSound(u64),
    MoveSound { id: u64, board: u64, to: usize },
    /// Makes a profile for the app with this file name.
    AddProfile { name: String, app: String },
    EditProfile(Profile),
    DeleteProfile(u64),
    Undo,
    Settings(Settings),
    Learn(BindTarget),
    CancelLearn,
    /// The window heard a key for the keybind that's being set, because the background app can't.
    #[cfg(target_os = "linux")]
    Learned(Bind),
    ClearBind(BindTarget),
    StartWithWindows(bool),
    CheckForUpdates,
    InstallUpdate,
    ShowWindow,
    /// An update sends this to the version before it, so it has to stay as it is.
    Quit,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Request {
    pub commands: Vec<Command>,
    /// True for the window, false for one-off commands.
    pub window: bool,
    /// The user is typing in a text box, so keybinds should hold back.
    pub typing: bool,
    /// The config the window already has.
    pub seen: u64,
    pub seen_notice: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Response {
    pub revision: u64,
    /// Only sent when it changed.
    pub config: Option<Config>,
    pub status: Status,
    pub notices: Vec<Notice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub info: Info,
    pub mic_level: f32,
    pub out_level: f32,
    /// Sounds playing now, with how far along each one is.
    pub playing: Vec<(u64, f32)>,
    pub learning: Option<BindTarget>,
    /// The profile that's in use now.
    pub profile: Option<u64>,
    /// Files still being added.
    pub importing: usize,
    pub start_with_windows: bool,
    pub keys: Keys,
    pub update: Update,
    /// Milliseconds from launch until keybinds worked.
    pub ready_in: f32,
    /// Counts up each time the window is asked to come forward.
    pub focus: u64,
}

/// How keys reach Eternal Voice while another app has the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keys {
    /// It sees all of them itself.
    #[default]
    Direct,
    /// The desktop passes on those that the user agreed to.
    #[cfg(target_os = "linux")]
    Desktop,
    /// They don't.
    #[cfg(target_os = "linux")]
    Missing,
}

/// How far along updating is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Update {
    #[default]
    Unknown,
    Checking,
    /// There's nothing newer.
    Newest,
    Available(String),
    /// With how much of it has arrived, from 0 to 1.
    Downloading(String, f32),
    /// It's here, and goes in once nobody is listening.
    Ready(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    pub kind: NoticeKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeKind {
    Problem,
    News,
    /// Comes with an undo button.
    Deleted,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_becomes_a_working_config() {
        let mut c: Config = serde_json::from_str("{}").unwrap();
        c.tidy();
        assert_eq!(c.boards.len(), 1);
        assert!(c.board(c.active).is_some());
    }

    #[test]
    fn repairs_missing_boards_and_reused_ids() {
        let mut c: Config = serde_json::from_str(
            r#"{"boards":[{"id":40,"name":"Memes","sounds":[
                {"id":77,"name":"a","file":"a.mp3","frames":10,"peaks":[],"volume":9,"from":0.9,"to":0.1}]}],
                "active":3,"next_id":5}"#,
        )
        .unwrap();
        c.tidy();
        assert_eq!((c.active, c.next_id), (40, 78));
        let s = c.sound(77).unwrap();
        assert!(s.volume == MAX_VOLUME && s.from < s.to);
    }

    #[test]
    fn noise_settings_from_before_profiles_still_count() {
        let c: Config = serde_json::from_str(
            r#"{"settings":{"mic":"usb","noise_reduction":true,"noise_gate":true,"gate_level":-32.0,"icon":3}}"#,
        )
        .unwrap();
        let noise = Noise { reduction: true, strength: 100.0, gate: true, gate_level: -32.0 };
        assert_eq!((c.settings.noise, c.settings.icon, c.profiles.len()), (noise, 3, 0));
        // And they go back into the file under the names that older versions know.
        let saved = serde_json::to_value(&c).unwrap();
        assert_eq!(saved["settings"]["noise_reduction"], true);
        assert_eq!(saved["settings"]["gate_level"], -32.0);
    }
}
