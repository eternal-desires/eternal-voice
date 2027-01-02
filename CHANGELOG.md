# Changes

## Unreleased

- Eternal Voice runs on Linux. It makes its own virtual microphone there, with PipeWire or PulseAudio, so there's no
  driver to install. Keybinds come straight from the keyboard if you allow that, or else from the desktop. See the README
  for how to build and install it.

## 1.5.0

Codename: Chameleon

- App profiles: while an app that you choose is open, Eternal Voice uses the microphone, headphones and noise settings
  that you picked for it, and goes back to normal when the app closes. Devices are remembered by name, so a headset is
  found again after it was unplugged. While it isn't connected, everything stays normal.
- Noise reduction has a strength, for when taking out all of the noise makes your voice sound thin.
- The taskbar shows the icon that you chose. Installed copies always had the original one there, because Windows took it
  from the Start menu.
- After a damaged settings file made Eternal Voice start fresh, newly added sounds no longer overwrite the files of the
  old ones.

## 1.4.1

- In the modern layout, a board's new name is kept when you click a colour, Settings or a sound right after typing it.
- The board tabs scroll with the mouse wheel and follow the board you pick, and the menu of all boards scrolls when they
  don't fit.
- After "Add keybind", a click anywhere else stops waiting for a key, so a stray click no longer binds the next key you
  type.
- A hold-to-play sound starts only with the left mouse button and always stops when you let go, in both layouts.
- Long keybinds fit under small tiles, and "Stop sounds" no longer runs under the switches in a narrower window.
- "Mute for me" remembers the volume to go back to after a restart.
- The chosen taskbar icon is no longer swapped back to the old one when the window opens.

## 1.4.0

- A new layout, and the one a new window starts with: sections on the left, boards as tabs above the sounds, and the
  sound or board you pick in a panel on the right. Sounds show as large or small tiles or as a list, and the
  microphone's switches and the volumes are in a bar along the bottom. Settings › Appearance goes back to the classic
  layout.
- OLED colours: black, with white text and highlights.
- A theme colour, which swaps the yellow highlights, or the new layout's cyan, for one of the pad colours.
- A choice of icons for the taskbar, the tray and the window.

## 1.3.0

- Settings has noise reduction for your microphone, which takes out fans, hum and typing, and a noise gate that silences
  it while you aren't talking, with a level to set. Both are off at first. With noise reduction on, others hear you
  30 ms later.

## 1.2.2

- Starts with Windows again after an antivirus program has removed and restored it. Its sign-in task is now made new each
  time instead of being updated, and the usual startup list is a backup in case the task doesn't run.

## 1.2.1

The first version on GitHub, and the first one called Eternal Voice.

- Updates itself. It looks for a new version once a day and installs it when no app is listening to you. If a new version
  doesn't start, the old one comes back.
- Settings has a button to check for updates, and a switch to turn the automatic ones off.
- The setup offers to install VB-CABLE, so you don't need another program for the virtual microphone.
