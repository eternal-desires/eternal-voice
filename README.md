# Eternal Voice

A soundboard for Windows that plays into your microphone, written in Rust. Your voice and your sounds go into a virtual
microphone, and Discord, games and recorders listen to that. There are no voice changers.

![Eternal Voice's window, with three sounds playing](docs/window.png)

## Install

1. Download
   [EternalVoice-Setup.exe](https://github.com/eternal-desires/eternal-voice/releases/latest/download/EternalVoice-Setup.exe)
   and open it. It installs for your account only, adds Eternal Voice to the Start menu, and makes it start when you
   sign in. The file has no paid code signing certificate, so Windows may say that it protected your PC. "More info" and
   then "Run anyway" gets you past that.
2. If the PC has no virtual microphone, or only Voicemod's, the setup offers to install VB-CABLE, which it carries
   along. That's a driver that links a pretend speaker to a pretend microphone. Windows asks for an administrator's
   permission, and the PC has to restart afterwards. You can skip this and do it later in Eternal Voice's settings.
3. In Discord or your game, choose the microphone that Eternal Voice names in the bottom right corner.
   With VB-CABLE, that's "CABLE Output (VB-Audio Virtual Cable)".

VB-CABLE is made by VB-Audio and comes from [www.vb-cable.com](https://www.vb-cable.com). It is donationware, all
participations are welcome. It has its own [licence](https://vb-audio.com/Services/licensing.htm). Companies and
institutions that hand out Eternal Voice together with VB-CABLE may have to buy licences for it.

**If you have Voicemod,** Eternal Voice can use its virtual microphone instead of VB-CABLE. Voicemod turns that off in
Windows whenever it closes, so Eternal Voice turns it back on, and off again when you quit Eternal Voice. It goes away
when you uninstall Voicemod. Quit Voicemod while you use Eternal Voice. If both play into the same virtual microphone,
people hear you twice.

To remove it, use Windows' list of installed apps or run `EternalVoice.exe uninstall`. Your sounds and settings stay in
`%APPDATA%\Eternal Voice` until you delete that folder. VB-CABLE stays too, because other programs may use it. It has
its own entry in the list of installed apps.

### Updates

Eternal Voice looks for a new version here on GitHub once a day, a minute after it starts at the earliest. It downloads
it and installs it once no app is listening to you, no sound is playing and the window is closed, or the next time it
starts. If the new version doesn't start properly, the old one comes back.

Settings has a switch to turn that off and a button to check for updates yourself. Nothing else goes over the internet.

## Use

- **Add sounds** with the button or by dropping files on the window. Eternal Voice keeps its own copy of each file. It
  reads MP3, WAV, OGG, Opus, FLAC, AAC/M4A and AIFF, and the sound of MP4, MOV, MKV and WebM videos.
- **Click a pad** to play it. **Right-click** it to set a keybind, trim it, change its volume, loop it, choose who hears
  it, or choose what a second press does (restart, stop, overlap, or play only while held).
- **Drag pads** to reorder them, or onto another board to move them.
- **Keybinds** work in any app. They can be a single key or a combination, and middle click and the side mouse buttons
  work too. Other keys held at the same time, such as W while running, don't get in the way. The app in front still
  receives the key.
- By default, only the selected board's keybinds respond, so boards can share keys. A board can have its own keybind to
  switch to it.
- **Noise reduction** in Settings takes fans, hum and typing out of your microphone, and a **noise gate** silences it
  while you aren't talking. Both are off until you turn them on.
- **App profiles** in Settings switch your microphone, headphones and noise settings while an app is open, such as a VR
  headset's while you're in VR. Choose the app from the ones that are open, or its .exe file. When it closes, everything
  goes back to normal within two seconds. If a profile's device isn't connected, everything stays normal until it is.
- **Settings › Appearance** chooses the modern or the classic layout, light, dark or OLED colours, a theme colour and
  the app icon.
- **Closing the window** leaves Eternal Voice running in the tray. Quit from the tray icon's menu.

Windows hides keys from normal apps while a program that runs as administrator is in front. If a game needs that, run
Eternal Voice as administrator too.

### Commands

For shortcuts, scripts or a Stream Deck:

```
EternalVoice.exe play Vine boom
EternalVoice.exe stop
EternalVoice.exe quit
```

## How it stays light

One exe runs as two processes. The background one holds the audio, keybinds and tray icon. The window is a separate
process that only exists while it's open.

Measured on the PC it was written on:

| | |
|---|---|
| Launch until keybinds work | 19 to 33 ms |
| Key press until the virtual microphone carries the sound, through VB-CABLE | 120 to 129 ms |
| The same through Voicemod's virtual microphone | 35 to 71 ms |
| Delay of your voice, through VB-CABLE | 113 to 135 ms |
| Background memory (private) | about 4 MB |
| Background CPU while carrying the mic | 0.2 to 0.3% of one core |
| The same with noise reduction and the noise gate | about 3% of one core and 5 MB more, and your voice 30 ms later |
| An app profile, with 300 programs running | about 0.4% of one core more |
| Window memory, while open | about 100 MB |

- VB-CABLE's part of the delay is its own buffer of 7168 samples. `VBCABLE_ControlPanel.exe` in
  `C:\Program Files\VB\CABLE` can make it smaller, but too small a buffer crackles.
- It starts from a logon task, because Windows delays programs in the usual startup list. That list is only a backup.
- Only with an app profile does it look at which programs are running, every two seconds.
- It only opens your microphone while some app listens to the virtual one, or while Eternal Voice's window is open.
- `%APPDATA%\Eternal Voice\eternal-voice.log` notes how long each start took, and how long after you signed in it was
  ready.

## Build

Needs Rust 1.97 or later with the MSVC toolchain.

```
cargo build --release
cargo test --release
cargo test --release e2e -- --ignored --nocapture --test-threads 1
```

The last one uses the real audio devices and needs a virtual cable and the release build. It plays a very quiet tone
into the virtual microphone, presses F24, and turns Voicemod's virtual microphone off and on. Quit your own Eternal
Voice first.

Any copy with "setup" in its name installs itself when it's opened, so `target\release\eternal-voice.exe` is also the
installer.

`--features drive` builds a copy whose window a script can operate through a file. See `src/window/drive.rs`. In such a
copy, `ETERNAL_VOICE_FAKE_CABLE` set to `ok`, `declined` or `failed` stands in for VB-CABLE's setup, and
`ETERNAL_VOICE_UPDATES` and `ETERNAL_VOICE_UPDATE_KEY` can point it to another place for updates and the public key they
are signed with.

Set `ETERNAL_VOICE_DATA` to a folder to run a separate copy that doesn't touch your own sounds, settings or startup
entry.

| Where | What |
|---|---|
| `src/background.rs` | Hidden window, keyboard input, tray icon |
| `src/app.rs` | Boards, sounds, what each key does, and which profile is in use |
| `src/audio/engine.rs` | Audio threads, choosing devices, noticing listeners |
| `src/audio/` | Decoding, resampling, mixing, the microphone's buffer |
| `src/ipc.rs` | The pipe between the two processes |
| `src/window/` | The interface (egui) |
| `src/install.rs`, `src/autostart.rs` | Installing, and starting with Windows |
| `src/update.rs` | Finding, checking and installing updates |
| `src/cable.rs`, `vendor/vb-cable/` | Offering and installing VB-CABLE, and its unmodified package |
| `crates/denoise/` | Noise reduction (Xiph.Org's RNNoise, ported to Rust) and the noise gate |

### Releasing

1. Raise the version in `Cargo.toml` and describe what's new in `CHANGELOG.md`.
2. Commit.
3. Run `release.ps1`. It tests, builds and signs the app, pushes to GitHub and publishes the release.

A release consists of the installer and `update.json`, which holds its version, size and SHA-256 hash, signed with
ECDSA P-256. The app only installs what matches that. The private key is in `%USERPROFILE%\.eternal-voice\release.key`
and never goes into this repository. Without it, installed copies can't be updated any more, so keep a backup.

Each release also lists the licences of the libraries in the app, in `THIRD-PARTY-LICENSES.txt`.
