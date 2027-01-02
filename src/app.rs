//! The background app's state. Keybinds, the tray and the window all act through here.

use crate::audio::clip::{self, Cache};
use crate::audio::devices::{Device, DeviceList, KnownDevice};
use crate::audio::engine::{Engine, Selection};
use crate::audio::mixer::{AtomicF32, Voice};
use crate::audio::sessions;
use crate::keys::{self, Bind, Key, KeyEvent};
use crate::model::*;
use crate::update;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What a keybind does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Sound(u64),
    Board(u64),
    StopAll,
    MuteMic,
}

/// Work for the main thread, which owns the tray icon and the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nudge {
    /// Keybinds, mute or similar changed.
    Refresh,
    ShowWindow,
    Quit,
}

pub struct App {
    state: Mutex<State>,
    engine: Engine,
    dir: PathBuf,
    save: Sender<()>,
    nudge: Box<dyn Fn(Nudge) + Send + Sync>,
}

struct State {
    config: Config,
    revision: u64,
    binds: Vec<(Bind, Action)>,
    live: Vec<Live>,
    cache: Cache,
    learning: Option<BindTarget>,
    typing: bool,
    importing: usize,
    notices: VecDeque<Notice>,
    next_notice: u64,
    start_with_windows: bool,
    keys: Keys,
    update: Update,
    ready_in: f32,
    focus: u64,
    /// The apps that have a profile, by their file names in small letters.
    watched: Vec<String>,
    /// Those of them that are open.
    open: Vec<String>,
    /// The profile in use.
    profile: Option<u64>,
}

struct Live {
    voice: Arc<Voice>,
    held: Option<Held>,
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Key(Key),
    Pad,
}

impl App {
    pub fn new(
        dir: PathBuf,
        nudge: impl Fn(Nudge) + Send + Sync + 'static,
    ) -> crate::audio::Result<Arc<Self>> {
        let (config, problem) = load(&dir);
        let engine = Engine::start(selection(&config.settings))?;
        let (save, saves) = channel();
        let app = Arc::new(Self {
            state: Mutex::new(State {
                config,
                revision: 1,
                binds: vec![],
                live: vec![],
                cache: Cache::default(),
                learning: None,
                typing: false,
                importing: 0,
                notices: VecDeque::new(),
                next_notice: 1,
                start_with_windows: false,
                keys: Keys::default(),
                update: Update::default(),
                ready_in: 0.0,
                focus: 0,
                watched: vec![],
                open: vec![],
                profile: None,
            }),
            engine,
            dir,
            save,
            nudge: Box::new(nudge),
        });
        {
            let mut s = app.lock();
            app.apply_settings(&mut s);
            s.rebind();
            if let Some(text) = problem {
                s.notice(NoticeKind::Problem, text);
            }
        }
        let saver = app.clone();
        let _ = std::thread::Builder::new().name("save".into()).spawn(move || {
            while saves.recv().is_ok() {
                // A slider sends dozens of changes a second. Write them once.
                std::thread::sleep(Duration::from_millis(400));
                while saves.try_recv().is_ok() {}
                saver.save_now();
            }
        });
        let follower = app.clone();
        let _ = std::thread::Builder::new().name("profiles".into()).spawn(move || follower.follow_apps());
        Ok(app)
    }

    /// Notices when an app that has a profile opens or closes, and when devices come and go.
    fn follow_apps(&self) {
        let moved = &self.engine.shared.devices_moved;
        // Systems only tell administrators about new processes, so everyone else has to look.
        const LOOK_AGAIN: u32 = 2000;
        let mut again = true;
        loop {
            let watched = self.lock().watched.clone();
            let idle = watched.is_empty();
            let open = if idle { Some(vec![]) } else { sessions::running(&watched) };
            if let Some(open) = open {
                let mut s = self.lock();
                if again || s.open != open {
                    s.open = open;
                    self.apply_settings(&mut s);
                }
            }
            again = moved.wait(if idle { u32::MAX } else { LOOK_AGAIN });
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The last thing to do before the process ends.
    pub fn leave(&self) {
        self.save_now();
        self.engine.leave();
    }

    pub fn save_now(&self) {
        let mut config = self.lock().config.clone();
        config.trash.retain(|t| !matches!(t, Trashed::Profile { .. }));
        if let Err(e) = store(&self.dir, &config) {
            crate::log!("can't save: {e}");
            self.notify(NoticeKind::Problem, format!("Couldn't save your changes: {e}"));
        }
    }

    pub fn set_ready(&self, ms: f32) {
        self.lock().ready_in = ms;
    }

    pub fn set_start_with_windows(&self, on: bool) {
        self.lock().start_with_windows = on;
    }

    #[cfg(target_os = "linux")]
    pub fn set_keys(&self, keys: Keys) {
        self.lock().keys = keys;
    }

    #[cfg(windows)]
    pub fn set_update(&self, update: Update) {
        self.lock().update = update;
    }

    #[cfg(windows)]
    pub fn updates_itself(&self) -> bool {
        self.lock().config.settings.auto_update
    }

    /// Whether nobody would notice if the app went away for a moment.
    #[cfg(windows)]
    pub fn is_idle(&self) -> bool {
        let mut s = self.lock();
        s.live.retain(|l| !l.voice.is_over());
        let busy = !s.live.is_empty() || s.importing > 0;
        drop(s);
        let shared = &self.engine.shared;
        let heard = shared.listening.load(Relaxed) && self.engine.info().virtual_mic.is_some();
        !busy && !heard && !shared.window_open.load(Relaxed)
    }

    pub fn notify(&self, kind: NoticeKind, text: String) {
        self.lock().notice(kind, text);
    }

    /// On Linux, the sound server looks after devices that were asleep.
    #[cfg(windows)]
    pub fn wake(&self) {
        self.engine.wake();
    }

    pub fn window_closed(&self) {
        {
            let mut s = self.lock();
            s.typing = false;
            s.learning = None;
            // Nothing is left to say that the mouse button came up.
            s.stop_where(|l| l.held == Some(Held::Pad));
        }
        self.engine.set_window_open(false);
        (self.nudge)(Nudge::Refresh);
    }

    /// Asks an open window to come forward.
    pub fn focus_window(&self) {
        self.lock().focus += 1;
    }

    /// Whether the microphone is muted, whether keybinds are on, and which icon style to show.
    pub fn tray_state(&self) -> (bool, bool, u8) {
        let s = self.lock();
        (s.config.settings.mic_muted, s.config.settings.binds_on, s.config.settings.icon)
    }

    /// Watching the mouse costs something with every movement, so only do it when needed.
    #[cfg(windows)]
    pub fn needs_mouse(&self) -> bool {
        let s = self.lock();
        s.learning.is_some() || s.binds.iter().any(|(b, _)| keys::is_mouse(b.key))
    }

    /// Every shortcut of every board and what it's for, for a desktop that passes them on. It asks the
    /// user about each new one, so that had better not happen whenever they pick another board.
    #[cfg(target_os = "linux")]
    pub fn shortcuts(&self) -> Vec<(Bind, String)> {
        let s = self.lock();
        let c = &s.config;
        if !c.settings.binds_on {
            return vec![];
        }
        let mut all: Vec<(Bind, String)> = Vec::new();
        let mut add = |bind: Option<Bind>, what: String| {
            let Some(bind) = bind else { return };
            match all.iter_mut().find(|(b, _)| *b == bind) {
                Some((_, others)) => *others = format!("{others}, {what}"),
                None => all.push((bind, what)),
            }
        };
        add(c.settings.stop_all, "Stop all sounds".into());
        add(c.settings.mute_mic, "Mute your microphone".into());
        for board in &c.boards {
            add(board.bind, format!("Switch to {}", board.name));
            for sound in &board.sounds {
                add(sound.bind, format!("Play {}", sound.name));
            }
        }
        all
    }

    pub fn change_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.lock();
        f(&mut s.config.settings);
        self.changed(&mut s);
    }

    /// Call after any change to the config.
    fn changed(&self, s: &mut State) {
        s.revision += 1;
        s.rebind();
        self.apply_settings(s);
        let _ = self.save.send(());
        (self.nudge)(Nudge::Refresh);
    }

    fn apply_settings(&self, s: &mut State) {
        let shared = &self.engine.shared;
        let mut watched: Vec<String> =
            s.config.profiles.iter().filter(|p| p.on).map(|p| p.app.to_lowercase()).collect();
        watched.sort();
        watched.dedup();
        if watched != s.watched {
            s.watched = watched;
            shared.devices_moved.set();
        }
        let set = &s.config.settings;
        let devices = self.engine.info().devices;
        let profile = in_use(&s.config.profiles, &s.open, &devices);
        let (mut picked, mut noise) = (selection(set), set.noise);
        if let Some(p) = profile {
            let id = |known: &Option<KnownDevice>, all: &[Device]| Some(known.as_ref()?.find(all)?.id.clone());
            picked.mic = id(&p.mic, &devices.inputs).or(picked.mic);
            picked.monitor = id(&p.monitor, &devices.outputs).or(picked.monitor);
            noise = p.noise;
        }
        if s.profile != profile.map(|p| p.id) {
            s.profile = profile.map(|p| p.id);
            match profile {
                Some(p) => crate::log!("profile: using {:?} for {}", p.name, p.app),
                None => crate::log!("profile: back to normal"),
            }
        }
        shared.mic_gain.set(gain(set.mic_volume));
        shared.out_gain.set(gain(set.out_volume));
        shared.monitor_gain.set(gain(set.monitor_volume));
        shared.mic_muted.store(set.mic_muted, Relaxed);
        shared.hear_mic.store(set.hear_mic, Relaxed);
        shared.denoise_strength.set(noise.strength);
        shared.denoise.store(noise.reduction, Relaxed);
        shared.gate_db.set(noise.gate_level.clamp(GATE_LOWEST, 0.0));
        shared.gate.store(noise.gate, Relaxed);
        shared.always_on.store(set.always_on, Relaxed);
        shared.kick();
        self.engine.select(picked);
        for l in &s.live {
            if let Some(sound) = s.config.sound(l.voice.sound) {
                l.voice.gain.set(sound_gain(set, sound));
            }
        }
    }

    pub fn key(&self, event: KeyEvent) {
        let mut s = self.lock();
        let bind = match event {
            KeyEvent::Up(key) => return s.stop_where(|l| l.held == Some(Held::Key(key))),
            KeyEvent::Down(bind) => bind,
        };
        if let Some(target) = s.learning.take() {
            if bind.key != keys::ESCAPE {
                s.set_bind(target, Some(bind));
                self.changed(&mut s);
            }
            return (self.nudge)(Nudge::Refresh);
        }
        if s.typing || !s.config.settings.binds_on {
            return;
        }
        for action in keys::matches(&s.binds, bind) {
            match action {
                Action::Sound(id) => self.press(&mut s, id, Held::Key(bind.key)),
                Action::StopAll => s.stop_where(|_| true),
                Action::MuteMic => {
                    s.config.settings.mic_muted ^= true;
                    self.changed(&mut s);
                }
                Action::Board(id) => {
                    s.config.active = id;
                    self.changed(&mut s);
                }
            }
        }
    }

    fn press(&self, s: &mut State, id: u64, by: Held) {
        s.live.retain(|l| !l.voice.is_over());
        let Some(sound) = s.config.sound(id).cloned() else { return };
        let playing = |l: &Live| l.voice.sound == id && !l.voice.stop.load(Relaxed);
        match sound.mode {
            Mode::Toggle if s.live.iter().any(playing) => {
                return s.stop_where(|l| l.voice.sound == id);
            }
            Mode::Overlap => {}
            _ => s.stop_where(|l| l.voice.sound == id),
        }
        if sound.solo {
            s.stop_where(|_| true);
        }
        let clip = s.cache.get(&self.dir.join("sounds"), &sound.file, sound.frames);
        let others = sound.heard_by != HeardBy::OnlyMe;
        let me = sound.heard_by != HeardBy::OnlyOthers;
        let at = |f: f32| (sound.frames as f64 * f as f64) as usize;
        let voice = Arc::new(Voice {
            sound: id,
            clip,
            start: at(sound.from),
            end: at(sound.to).max(at(sound.from) + 1),
            looping: sound.looping,
            gain: AtomicF32::new(sound_gain(&s.config.settings, &sound)),
            stop: AtomicBool::new(false),
            pos: AtomicUsize::new(at(sound.from)),
            outputs: AtomicUsize::new(others as usize + me as usize),
        });
        self.engine.play(voice.clone(), others, me);
        let held = (sound.mode == Mode::Hold).then_some(by);
        s.live.push(Live { voice, held });
    }

    /// Carries out what the window asked for and reports back.
    pub fn handle(self: &Arc<Self>, request: Request) -> Response {
        for command in request.commands {
            self.run(command);
        }
        if request.window {
            self.engine.set_window_open(true);
        }
        let info = self.engine.info();
        let shared = &self.engine.shared;
        let mut s = self.lock();
        if request.window {
            s.typing = request.typing;
            // The next window doesn't have to show them again.
            s.notices.retain(|n| n.id > request.seen_notice);
        }
        s.live.retain(|l| !l.voice.is_over());
        let take = |level: &AtomicF32| {
            let v = level.get();
            level.set(0.0);
            v
        };
        let playing = s.live.iter().filter(|l| !l.voice.stop.load(Relaxed));
        Response {
            revision: s.revision,
            config: (request.seen != s.revision).then(|| s.config.clone()),
            status: Status {
                info,
                mic_level: take(&shared.mic_level),
                out_level: take(&shared.out_level),
                playing: playing.map(|l| (l.voice.sound, l.voice.progress())).collect(),
                learning: s.learning,
                profile: s.profile,
                importing: s.importing,
                start_with_windows: s.start_with_windows,
                keys: s.keys,
                update: s.update.clone(),
                ready_in: s.ready_in,
                focus: s.focus,
            },
            notices: s.notices.iter().filter(|n| n.id > request.seen_notice).cloned().collect(),
        }
    }

    pub fn run(self: &Arc<Self>, command: Command) {
        let mut s = self.lock();
        match command {
            Command::Press(id) => return self.press(&mut s, id, Held::Pad),
            Command::Release(id) => {
                return s.stop_where(|l| l.voice.sound == id && l.held == Some(Held::Pad));
            }
            Command::PlayNamed(name) => {
                let wanted = name.to_lowercase();
                let mut all = s.config.boards.iter().flat_map(|b| &b.sounds);
                return match all.find(|x| x.name.to_lowercase() == wanted).map(|x| x.id) {
                    Some(id) => self.press(&mut s, id, Held::Pad),
                    None => {
                        s.notice(NoticeKind::Problem, format!("There's no sound called \"{name}\"."))
                    }
                };
            }
            Command::Stop(id) => return s.stop_where(|l| l.voice.sound == id),
            Command::StopAll => return s.stop_where(|_| true),
            Command::Learn(target) => {
                s.learning = Some(target);
                return (self.nudge)(Nudge::Refresh);
            }
            Command::CancelLearn => {
                s.learning = None;
                return (self.nudge)(Nudge::Refresh);
            }
            #[cfg(target_os = "linux")]
            Command::Learned(bind) => {
                if s.learning.is_none() {
                    return;
                }
                if keys::linux::is_for_typing(bind) {
                    let text = "Your desktop would take that key away from every other app. Add Ctrl or Alt, or use one like F8.";
                    return s.notice(NoticeKind::Problem, text.into());
                }
                drop(s);
                return self.key(KeyEvent::Down(bind));
            }
            Command::CheckForUpdates => return update::ask(update::Ask::Check),
            Command::InstallUpdate => return update::ask(update::Ask::Install),
            Command::ShowWindow => return (self.nudge)(Nudge::ShowWindow),
            Command::Quit => return (self.nudge)(Nudge::Quit),
            Command::StartWithWindows(on) => {
                drop(s);
                return self.start_with_windows(on);
            }
            Command::Import { board, paths } => {
                drop(s);
                return self.import(board, paths);
            }

            Command::AddBoard => {
                let id = s.config.new_id();
                let color = s.config.boards.len() as u8;
                let name = format!("Board {}", s.config.boards.len() + 1);
                s.config.boards.push(Board { id, name, color, bind: None, sounds: vec![] });
                s.config.active = id;
            }
            Command::EditBoard { id, name, color } => {
                if let Some(b) = s.config.board_mut(id) {
                    (b.name, b.color) = (name, color);
                }
            }
            Command::DeleteBoard(id) => {
                if s.config.boards.len() < 2 {
                    return;
                }
                let Some(index) = s.config.boards.iter().position(|b| b.id == id) else { return };
                let board = s.config.boards.remove(index);
                s.stop_where(|l| board.sounds.iter().any(|x| x.id == l.voice.sound));
                if s.config.active == id {
                    s.config.active = s.config.boards[index.min(s.config.boards.len() - 1)].id;
                }
                s.notice(NoticeKind::Deleted, format!("Deleted the board {}", board.name));
                s.config.trash.push(Trashed::Board { index, board });
            }
            Command::MoveBoard { id, to } => {
                let Some(from) = s.config.boards.iter().position(|b| b.id == id) else { return };
                let board = s.config.boards.remove(from);
                let to = to.min(s.config.boards.len());
                s.config.boards.insert(to, board);
            }
            Command::SelectBoard(id) => {
                if s.config.board(id).is_some() {
                    s.config.active = id;
                }
            }
            Command::EditSound(mut new) => {
                new.tidy();
                let Some(old) = s.config.sound_mut(new.id) else { return };
                // The window can change how a sound plays, but not which recording it is.
                new.file = std::mem::take(&mut old.file);
                new.frames = old.frames;
                new.peaks = std::mem::take(&mut old.peaks);
                new.level = old.level;
                new.bind = old.bind;
                *old = new;
            }
            Command::DeleteSound(id) => {
                let mut found = None;
                for b in &mut s.config.boards {
                    if let Some(index) = b.sounds.iter().position(|x| x.id == id) {
                        found = Some((b.id, index, b.sounds.remove(index)));
                    }
                }
                let Some((board, index, sound)) = found else { return };
                s.stop_where(|l| l.voice.sound == id);
                s.cache.forget(&sound.file);
                s.notice(NoticeKind::Deleted, format!("Deleted {}", sound.name));
                s.config.trash.push(Trashed::Sound { board, index, sound });
            }
            Command::MoveSound { id, board, to } => {
                if s.config.board(board).is_none() {
                    return;
                }
                let mut moved = None;
                for b in &mut s.config.boards {
                    if let Some(i) = b.sounds.iter().position(|x| x.id == id) {
                        moved = Some(b.sounds.remove(i));
                    }
                }
                if let (Some(sound), Some(b)) = (moved, s.config.board_mut(board)) {
                    let to = to.min(b.sounds.len());
                    b.sounds.insert(to, sound);
                }
            }
            Command::AddProfile { name, app } => {
                let id = s.config.new_id();
                let noise = s.config.settings.noise;
                s.config.profiles.push(Profile { id, name, app, on: true, mic: None, monitor: None, noise });
            }
            Command::EditProfile(mut new) => {
                new.noise.tidy();
                let Some(old) = s.config.profiles.iter_mut().find(|p| p.id == new.id) else { return };
                *old = new;
            }
            Command::DeleteProfile(id) => {
                let Some(index) = s.config.profiles.iter().position(|p| p.id == id) else { return };
                let profile = s.config.profiles.remove(index);
                s.notice(NoticeKind::Deleted, format!("Deleted the profile {}", profile.name));
                s.config.trash.push(Trashed::Profile { index, profile });
            }
            Command::Undo => match s.config.trash.pop() {
                Some(Trashed::Profile { index, profile }) => {
                    let index = index.min(s.config.profiles.len());
                    s.config.profiles.insert(index, profile);
                }
                Some(Trashed::Board { index, board }) => {
                    let index = index.min(s.config.boards.len());
                    s.config.active = board.id;
                    s.config.boards.insert(index, board);
                }
                Some(Trashed::Sound { board, index, sound }) => {
                    if let Some(b) = s.config.home_for(board) {
                        let index = index.min(b.sounds.len());
                        b.sounds.insert(index, sound);
                    }
                }
                None => return,
            },
            Command::Settings(mut new) => {
                // Keybinds only change through Learn and ClearBind.
                let old = &s.config.settings;
                (new.stop_all, new.mute_mic) = (old.stop_all, old.mute_mic);
                s.config.settings = new;
            }
            Command::ClearBind(target) => s.set_bind(target, None),
        }
        self.changed(&mut s);
    }

    fn start_with_windows(self: &Arc<Self>, on: bool) {
        // Task Scheduler can take a moment to answer.
        let app = self.clone();
        let _ = std::thread::Builder::new().name("autostart".into()).spawn(move || {
            let exe = std::env::current_exe().unwrap_or_default();
            if let Err(e) = crate::autostart::set(&exe, on) {
                crate::log!("autostart: {e}");
                let text = format!("Couldn't change whether Eternal Voice starts when you sign in: {e}");
                app.notify(NoticeKind::Problem, text);
            }
            app.set_start_with_windows(crate::autostart::is_on());
        });
    }

    fn import(self: &Arc<Self>, board: u64, paths: Vec<PathBuf>) {
        let app = self.clone();
        let files = expand(paths);
        self.lock().importing += files.len();
        let _ = std::thread::Builder::new().name("import".into()).spawn(move || {
            let folder = app.dir.join("sounds");
            let _ = std::fs::create_dir_all(&folder);
            for path in files {
                let id = app.lock().config.new_id();
                let added = add_file(&folder, id, &path);
                let mut s = app.lock();
                s.importing -= 1;
                match added {
                    Ok(sound) => {
                        if let Some(b) = s.config.home_for(board) {
                            b.sounds.push(sound);
                        }
                        app.changed(&mut s);
                    }
                    Err(e) => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice(NoticeKind::Problem, format!("Couldn't add {name}. {e}"));
                    }
                }
            }
        });
    }
}

impl Config {
    /// The board with this id, or the selected one if it's gone by now.
    fn home_for(&mut self, board: u64) -> Option<&mut Board> {
        let id = if self.board(board).is_some() { board } else { self.active };
        self.board_mut(id)
    }
}

impl State {
    /// Marks matching sounds to fade out.
    fn stop_where(&mut self, which: impl Fn(&Live) -> bool) {
        for l in self.live.iter().filter(|l| which(l)) {
            l.voice.stop.store(true, Relaxed);
        }
    }

    fn notice(&mut self, kind: NoticeKind, text: String) {
        self.notices.push_back(Notice { id: self.next_notice, text, kind });
        self.next_notice += 1;
        if self.notices.len() > 20 {
            self.notices.pop_front();
        }
    }

    fn set_bind(&mut self, target: BindTarget, bind: Option<Bind>) {
        let slot = match target {
            BindTarget::Sound(id) => self.config.sound_mut(id).map(|s| &mut s.bind),
            BindTarget::Board(id) => self.config.board_mut(id).map(|b| &mut b.bind),
            BindTarget::StopAll => Some(&mut self.config.settings.stop_all),
            BindTarget::MuteMic => Some(&mut self.config.settings.mute_mic),
        };
        if let Some(slot) = slot {
            *slot = bind;
        }
    }

    fn rebind(&mut self) {
        let c = &self.config;
        let mut binds = Vec::new();
        binds.extend(c.settings.stop_all.map(|b| (b, Action::StopAll)));
        binds.extend(c.settings.mute_mic.map(|b| (b, Action::MuteMic)));
        for board in &c.boards {
            binds.extend(board.bind.map(|b| (b, Action::Board(board.id))));
            if c.settings.binds_everywhere || board.id == c.active {
                let sounds = board.sounds.iter();
                binds.extend(sounds.filter_map(|s| Some((s.bind?, Action::Sound(s.id)))));
            }
        }
        self.binds = binds;
    }
}

fn selection(s: &Settings) -> Selection {
    Selection { mic: s.mic.clone(), cable: s.cable.clone(), monitor: s.monitor.clone() }
}

/// The first profile whose app is open and whose devices are all connected. While one is missing,
/// everything stays normal, and the profile takes over as soon as it's there.
fn in_use<'a>(profiles: &'a [Profile], open: &[String], devices: &DeviceList) -> Option<&'a Profile> {
    let there = |known: &Option<KnownDevice>, all| known.as_ref().is_none_or(|k| k.find(all).is_some());
    profiles.iter().find(|p| {
        p.on && open.contains(&p.app.to_lowercase())
            && there(&p.mic, &devices.inputs)
            && there(&p.monitor, &devices.outputs)
    })
}

fn sound_gain(settings: &Settings, sound: &Sound) -> f32 {
    gain(sound.volume) * if settings.even_loudness { sound.level } else { 1.0 }
}

/// Replaces folders with the files in them.
fn expand(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        match std::fs::read_dir(&path) {
            Ok(entries) => {
                let inside = entries.flatten().map(|e| e.path()).filter(|p| p.is_file());
                let mut inside: Vec<PathBuf> = inside.collect();
                inside.sort();
                files.extend(inside);
            }
            Err(_) => files.push(path),
        }
    }
    files
}

/// Copies a file into Eternal Voice's folder, so that it still works after the original is deleted.
fn add_file(folder: &Path, id: u64, path: &Path) -> Result<Sound, String> {
    let scan = clip::scan(path)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("audio").to_lowercase();
    let file = free_name(folder, id, &ext);
    std::fs::copy(path, folder.join(&file)).map_err(|e| format!("Copying it failed: {e}"))?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
    Ok(Sound {
        id,
        name: name.trim().chars().take(80).collect(),
        file,
        frames: scan.frames,
        peaks: scan.peaks,
        level: scan.level,
        volume: 1.0,
        bind: None,
        mode: Mode::default(),
        looping: false,
        solo: false,
        heard_by: HeardBy::default(),
        from: 0.0,
        to: 1.0,
    })
}

/// A file name that no other sound has. After the settings file was damaged, ids start over while the
/// old sounds are still there, and those mustn't be overwritten.
fn free_name(folder: &Path, id: u64, ext: &str) -> String {
    let taken = |name: &String| folder.join(name).exists();
    let others = (2..).map(|n| format!("{id}-{n}.{ext}"));
    std::iter::once(format!("{id}.{ext}")).chain(others).find(|n| !taken(n)).expect("numbers don't run out")
}

fn load(dir: &Path) -> (Config, Option<String>) {
    let path = dir.join("config.json");
    let mut problem = None;
    let mut config = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            crate::log!("config.json is damaged: {e}");
            // Keep the damaged file. The sounds themselves are untouched.
            let kept = dir.join("config.damaged.json");
            let _ = std::fs::rename(&path, &kept);
            problem = Some(format!(
                "Your settings file was damaged, so Eternal Voice started fresh. The old one is at {}.",
                kept.display()
            ));
            Config::default()
        }),
        Err(_) => Config::default(),
    };
    config.tidy();
    for t in std::mem::take(&mut config.trash) {
        let gone = match t {
            Trashed::Sound { sound, .. } => vec![sound],
            Trashed::Board { board, .. } => board.sounds,
            Trashed::Profile { .. } => vec![],
        };
        for s in gone {
            let _ = std::fs::remove_file(dir.join("sounds").join(s.file));
        }
    }
    (config, problem)
}

/// Writes to a second file first, so that a crash or power cut can't leave half a config.
fn store(dir: &Path, config: &Config) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let next = dir.join("config.json.new");
    std::fs::write(&next, serde_json::to_vec(config)?)?;
    std::fs::rename(&next, dir.join("config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::clip::tests::wav;

    /// An app with its own folder. It uses the real devices, but at zero volume.
    fn app(name: &str) -> (Arc<App>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("eternal-voice-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::new(dir.clone(), |_| {}).unwrap();
        app.change_settings(|s| (s.out_volume, s.monitor_volume) = (0.0, 0.0));
        (app, dir)
    }

    fn wait_for_import(app: &App) {
        while app.lock().importing > 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn add(app: &Arc<App>, dir: &Path, name: &str, secs: f32) -> u64 {
        let path = dir.join(format!("{name}.wav"));
        wav(&path, 48_000, &vec![[0.1; 2]; (48_000.0 * secs) as usize]);
        app.run(Command::Import { board: 1, paths: vec![path] });
        wait_for_import(app);
        let s = app.lock();
        let sound = s.config.boards[0].sounds.last().unwrap();
        assert_eq!(sound.name, name);
        sound.id
    }

    fn playing(app: &App) -> usize {
        app.lock().live.iter().filter(|l| !l.voice.stop.load(Relaxed)).count()
    }

    fn set_mode(app: &Arc<App>, id: u64, mode: Mode) {
        let mut sound = app.lock().config.sound(id).unwrap().clone();
        sound.mode = mode;
        app.run(Command::EditSound(sound));
    }

    fn bind(app: &App, id: u64, bind: Bind) {
        let mut s = app.lock();
        s.set_bind(BindTarget::Sound(id), Some(bind));
        s.rebind();
    }

    #[test]
    fn modes_decide_what_a_second_press_does() {
        let (app, dir) = app("modes");
        let id = add(&app, &dir, "long", 5.0);
        let press = || app.run(Command::Press(id));
        for (mode, after_two) in [(Mode::Restart, 1), (Mode::Toggle, 0), (Mode::Overlap, 2)] {
            set_mode(&app, id, mode);
            press();
            assert_eq!(playing(&app), 1, "{mode:?}");
            press();
            assert_eq!(playing(&app), after_two, "{mode:?}");
            app.run(Command::StopAll);
            assert_eq!(playing(&app), 0);
        }
        set_mode(&app, id, Mode::Hold);
        press();
        assert_eq!(playing(&app), 1);
        app.run(Command::Release(id));
        assert_eq!(playing(&app), 0);
    }

    #[test]
    fn learning_a_key_binds_it_and_then_it_plays() {
        let (app, dir) = app("learn");
        let id = add(&app, &dir, "horn", 5.0);
        let f5 = Bind { mods: keys::CTRL, key: 0x3F };
        let bound = || app.lock().config.sound(id).unwrap().bind;
        app.run(Command::Learn(BindTarget::Sound(id)));
        app.key(KeyEvent::Down(f5));
        assert_eq!(bound(), Some(f5));
        assert_eq!(playing(&app), 0, "the press that sets a keybind shouldn't play it yet");
        app.key(KeyEvent::Down(f5));
        assert_eq!(playing(&app), 1);

        // Escape leaves the old key alone.
        app.run(Command::Learn(BindTarget::Sound(id)));
        app.key(KeyEvent::Down(Bind { mods: 0, key: keys::ESCAPE }));
        assert_eq!(bound(), Some(f5));
    }

    #[test]
    fn only_the_selected_board_listens_unless_told_otherwise() {
        let (app, dir) = app("boards");
        let id = add(&app, &dir, "horn", 5.0);
        let key = Bind { mods: 0, key: 0x4F };
        bind(&app, id, key);
        app.run(Command::AddBoard);
        app.key(KeyEvent::Down(key));
        assert_eq!(playing(&app), 0);
        app.change_settings(|s| s.binds_everywhere = true);
        app.key(KeyEvent::Down(key));
        assert_eq!(playing(&app), 1);
    }

    #[test]
    fn typing_holds_keybinds_back() {
        let (app, dir) = app("typing");
        let id = add(&app, &dir, "horn", 5.0);
        let key = Bind { mods: 0, key: 0x02 };
        bind(&app, id, key);
        app.handle(Request { window: true, typing: true, ..Default::default() });
        app.key(KeyEvent::Down(key));
        assert_eq!(playing(&app), 0);
        app.window_closed();
        app.key(KeyEvent::Down(key));
        assert_eq!(playing(&app), 1);
    }

    #[test]
    fn deleting_can_be_undone_and_files_go_at_the_next_start() {
        let (app, dir) = app("undo");
        let a = add(&app, &dir, "a", 0.1);
        let b = add(&app, &dir, "b", 0.1);
        app.run(Command::DeleteSound(a));
        app.run(Command::Undo);
        let order: Vec<u64> = app.lock().config.boards[0].sounds.iter().map(|s| s.id).collect();
        assert_eq!(order, [a, b]);

        app.run(Command::DeleteSound(a));
        app.save_now();
        let file = |id| dir.join("sounds").join(format!("{id}.wav"));
        assert!(file(a).exists());
        let (config, problem) = load(&dir);
        assert!(problem.is_none() && config.trash.is_empty());
        assert!(!file(a).exists() && file(b).exists());
    }

    #[test]
    fn a_damaged_config_is_kept_and_reported() {
        let dir = std::env::temp_dir().join(format!("eternal-voice-app-{}-damaged", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), "{\"boards\": [{\"id\"").unwrap();
        let (config, problem) = load(&dir);
        assert_eq!(config, Config::default());
        assert!(problem.is_some() && dir.join("config.damaged.json").exists());
    }

    #[test]
    fn sounds_outlive_the_file_they_came_from() {
        let (app, dir) = app("copies");
        let id = add(&app, &dir, "horn", 0.1);
        let original = dir.join("horn.wav");
        let sample = std::fs::read(&original).unwrap();
        std::fs::remove_file(&original).unwrap();
        let file = app.lock().config.sound(id).unwrap().file.clone();
        assert_eq!(std::fs::read(dir.join("sounds").join(&file)).unwrap(), sample);

        // Ids start over when the settings are lost. The sounds from before have to survive that.
        std::fs::write(dir.join("sounds").join("70.wav"), "an older sound").unwrap();
        app.lock().config.next_id = 70;
        let new = add(&app, &dir, "drum", 0.1);
        assert_eq!((new, app.lock().config.sound(new).unwrap().file.as_str()), (70, "70-2.wav"));
        assert_eq!(std::fs::read(dir.join("sounds").join("70.wav")).unwrap(), b"an older sound");
    }

    fn profile(id: u64, app: &str, mic: Option<&str>, monitor: Option<&str>) -> Profile {
        let known = |name: &str| KnownDevice { id: format!("old {name}"), name: name.into() };
        let noise = Noise { reduction: true, strength: 60.0, ..Default::default() };
        let (name, app) = ("Game".into(), app.into());
        Profile { id, name, app, on: true, mic: mic.map(known), monitor: monitor.map(known), noise }
    }

    #[test]
    fn a_profile_needs_its_app_and_all_its_devices() {
        let device = |name: &str| Device { id: name.into(), name: name.into(), adapter: String::new() };
        let desk = DeviceList { inputs: vec![device("desk mic")], outputs: vec![device("desk")], ..Default::default() };
        let mut vr = desk.clone();
        vr.inputs.push(device("vr mic"));
        let half = vr.clone();
        vr.outputs.push(device("vr"));

        let mut all = vec![profile(1, "VR.exe", Some("vr mic"), Some("vr")), profile(2, "game.exe", None, None)];
        let used = |all: &[Profile], open: &[&str], devices| {
            let open: Vec<String> = open.iter().map(|o| o.to_string()).collect();
            in_use(all, &open, devices).map(|p| p.id)
        };
        assert_eq!(used(&all, &[], &vr), None);
        assert_eq!(used(&all, &["vr.exe"], &vr), Some(1));
        assert_eq!(used(&all, &["vr.exe"], &half), None, "its headphones are missing");
        assert_eq!(used(&all, &["vr.exe"], &desk), None);
        assert_eq!(used(&all, &["game.exe"], &desk), Some(2), "it doesn't ask for any device");
        assert_eq!(used(&all, &["game.exe", "vr.exe"], &vr), Some(1), "the first one wins");
        assert_eq!(used(&all, &["game.exe", "vr.exe"], &desk), Some(2));
        all[0].on = false;
        assert_eq!(used(&all, &["vr.exe"], &vr), None);
    }

    /// Follows this very process, which is certainly open.
    #[test]
    fn a_profile_changes_the_noise_settings_until_its_app_is_gone() {
        let (app, _) = app("profiles");
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_uppercase();
        let shared = &app.engine.shared;
        let now = || (shared.denoise.load(Relaxed), shared.denoise_strength.get());
        let until = |what: &str, ready: &dyn Fn() -> bool| {
            let start = std::time::Instant::now();
            while !ready() {
                assert!(start.elapsed() < Duration::from_secs(10), "never happened: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        assert_eq!(now(), (false, 100.0));

        app.run(Command::AddProfile { name: "Tests".into(), app: me });
        let mut p = app.lock().config.profiles[0].clone();
        p.noise = Noise { reduction: true, strength: 60.0, ..p.noise };
        app.run(Command::EditProfile(p.clone()));
        until("the profile takes over", &|| now() == (true, 60.0));
        assert_eq!(app.lock().profile, Some(p.id));
        assert!(!app.lock().config.settings.noise.reduction, "the normal settings stay as they are");

        // Its headset isn't plugged in, so nothing changes, and nobody is told about it.
        p.mic = Some(KnownDevice { id: "gone".into(), name: "Headset that nobody has".into() });
        app.run(Command::EditProfile(p.clone()));
        assert_eq!((now(), app.lock().profile), ((false, 100.0), None));
        assert!(app.lock().notices.is_empty());

        p.mic = None;
        app.run(Command::EditProfile(p.clone()));
        assert_eq!(now(), (true, 60.0));
        p.app = "no such program.exe".into();
        app.run(Command::EditProfile(p));
        until("back to normal", &|| now() == (false, 100.0) && app.lock().profile.is_none());
    }

    #[test]
    fn a_profile_picks_its_headset_up_again_after_it_was_unplugged() {
        let (app, _) = app("replug");
        // The real list has to be in first, or it would replace the pretended one.
        let start = std::time::Instant::now();
        while app.engine.info().devices == DeviceList::default() && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // Muted, so that nothing tries to open the pretended microphone.
        app.change_settings(|s| (s.mic, s.mic_muted) = (Some("desk".into()), true));
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        let mut p = profile(0, &me, Some("Headset (Index)"), None);
        app.run(Command::AddProfile { name: p.name.clone(), app: me });
        p.id = app.lock().config.profiles[0].id;
        app.run(Command::EditProfile(p.clone()));

        let without = app.engine.info().devices;
        let with = |id: &str, name: &str| {
            let mut all = without.clone();
            all.inputs.push(Device { id: id.into(), name: name.into(), adapter: "Index".into() });
            all
        };
        let settle = |devices: DeviceList, want: (Option<u64>, &str)| {
            let start = std::time::Instant::now();
            app.engine.pretend(devices.clone());
            loop {
                let used = app.lock().profile;
                let mic = app.engine.pretend(devices.clone()).mic;
                if (used, mic.as_deref()) == (want.0, Some(want.1)) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5), "{used:?} {mic:?} instead of {want:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        settle(without.clone(), (None, "desk"));
        settle(with("port 1", "Headset (Index)"), (Some(p.id), "port 1"));
        settle(without.clone(), (None, "desk"));
        settle(with("port 2", "Headset (2- Index)"), (Some(p.id), "port 2"));
        assert!(app.lock().notices.is_empty());
    }

    #[test]
    fn deleting_a_profile_can_be_undone_but_never_reaches_the_file() {
        let (app, dir) = app("profile-undo");
        app.run(Command::AddProfile { name: "Game".into(), app: "game.exe".into() });
        let p = app.lock().config.profiles[0].clone();
        app.run(Command::DeleteProfile(p.id));
        app.save_now();
        let saved = std::fs::read_to_string(dir.join("config.json")).unwrap();
        assert!(!saved.contains("game.exe"), "{saved}");
        app.run(Command::Undo);
        assert_eq!(app.lock().config.profiles, [p]);
    }

    #[test]
    fn unreadable_files_are_reported_and_skipped() {
        let (app, dir) = app("bad");
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        app.run(Command::Import { board: 1, paths: vec![text] });
        wait_for_import(&app);
        let s = app.lock();
        assert!(s.config.boards[0].sounds.is_empty());
        assert!(s.notices.back().unwrap().text.contains("notes.txt"));
    }
}
