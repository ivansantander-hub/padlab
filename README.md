<div align="center">

<img src="assets/icon/icon-256.png" width="112" alt="PadLab icon">

# PadLab

**A macOS app that tests your gamepad and turns it into a remote for your Mac and Claude Code.**

Raw stick values, the real input rate and rumble — what browser testers can't measure — plus a
controller mode with a panel that approves and answers all your Claude Code sessions, an app
switcher, jump-to-click and Claude Code voice.

[![CI](https://github.com/ivansantander-hub/padlab/actions/workflows/ci.yml/badge.svg)](https://github.com/ivansantander-hub/padlab/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Rust-edition%202024-orange?logo=rust)
![macOS](https://img.shields.io/badge/macOS-only-black?logo=apple)
![License: MIT](https://img.shields.io/badge/license-MIT-green)
![Languages](https://img.shields.io/badge/UI-Español%20·%20English-007aff)

<img src="docs/screenshots/live.png" width="860" alt="PadLab live view">

</div>

## Highlights

| | |
|---|---|
| 🎮 **Live** | Vector controller lit by what you press, 17-button checklist, trigger meters, event stream. |
| 🎯 **Precision** | Raw values with no deadzone: rim coverage in 72 sectors, output shape, drift and a suggested deadzone, resolution per axis, trigger travel and the real input rate (Hz). |
| 📳 **Rumble** | Eight patterns with live waveforms, motor and strength selection, triggers driving the motors. |
| 🩺 **Diagnosis** | A guided test, one step at a time, ending in a verdict and a Markdown report. |
| 🕹️ **Controller** | The pad drives your Mac: keys, mouse, scroll, a panel to approve and answer every Claude Code session, an app/window/tab switcher, jump-to-click, Claude Code voice and vibration when Claude finishes. |
| 📺 **TV control** | Off until you turn it on. The volume, Netflix and Prime Video, YouTube by voice, and your own videos, photos and music on the TV, all with the pad. |
| 📊 **Usage** | How much of your day goes through keyboard, trackpad, mouse, pad and voice — counts only, never keys. |

<p align="center"><img src="docs/screenshots/claude-panel.png" alt="Claude panel" width="820"><br><sub>Claude panel · every session and its conversation, answered from the couch</sub></p>

<table>
<tr>
<td><img src="docs/screenshots/precision.png" alt="Precision"><p align="center"><sub>Precision · raw stick rims, drift and input rate</sub></p></td>
<td><img src="docs/screenshots/rumble.png" alt="Rumble"><p align="center"><sub>Rumble · patterns and waveforms</sub></p></td>
</tr>
<tr>
<td><img src="docs/screenshots/controller.png" alt="Controller"><p align="center"><sub>Controller · editable button map and profiles</sub></p></td>
<td><img src="docs/screenshots/switcher.png" alt="Switcher"><p align="center"><sub>Switcher · open any app, jump by letter</sub></p></td>
</tr>
<tr>
<td><img src="docs/screenshots/brain.png" alt="Brain"><p align="center"><sub>Brain · agents that work while you do something else</sub></p></td>
<td><img src="docs/screenshots/brain-skills.png" alt="Skills"><p align="center"><sub>Brain · what they can do, and what they may</sub></p></td>
</tr>
</table>

## Controller mode in 30 seconds

| Pad | Does |
|---|---|
| **A / B** | Enter / Esc |
| **Y** | Talk: writes what you say in any app with Claude's voice (macOS dictation without it), pausing your music meanwhile; A sends it |
| **X** | Voice orders for the Mac: windows, apps, browser tabs, pages, menus, files, settings, music; X again does it; held, it also answers out loud. With the assistant on, Claude does the rest: forms, free phrases, tasks of several steps, and agents that go on working while you do something else |
| **Right stick · RT** | Mouse, which speeds up when held at the edge and is pulled to the buttons nearby · click and drag |
| **Left stick** | Scroll, also sideways |
| **With a panel open** | The mouse decides: over the panel, the left stick and RT move and click it; elsewhere, the page behind. LT + ← → puts the panel at a side |
| **Hold LB** | Switcher: open apps, windows, browser tabs — and apps not open yet, A to Z |
| **LB twice** | Claude panel: every Claude Code session and its conversation; approve, answer by voice, see what each command answered and the code changes, run commands and your project's tests, search what was said, change the permission mode, go back to a message, send screenshots, start and close agents, and go back to past ones, in all your accounts, kept apart in [spaces](docs/controller.md#spaces) that you make and move them between |
| **⌃⌥Space** (keyboard) | The Claude panel ready to write, from any app and also without the pad. With the panel open, just start writing. **Held, you talk to the Mac**, as with X |
| **LB twice, then LT** | The Brain: your agents, what they do and what they ask |
| **LB twice, then LT again** | The history; and the TV, when «TV control» is on: ← → volume, Y to say what to watch |
| **R3** | Jump mode: the d-pad hops between clickable elements |
| **Hold LT** | Second layer: copy (Y), paste (A), erase (X), screenshot (RT), Ctrl+C, page up/down, tabs, Voice Control |
| **View + Menu** | Turn controller mode on/off. In a game, where PadLab leaves the pad alone, hold them to open the Claude panel |

Every button is editable in the app and saved as readable JSON. Full guide:
**[docs/controller.md](docs/controller.md)** · usage tracking: **[docs/usage.md](docs/usage.md)** ·
the Brain and its agents: **[docs/brain.md](docs/brain.md)** ·
the TV: **[docs/tv.md](docs/tv.md)** · voice orders: **[docs/voice.md](docs/voice.md)**.

Not an Xbox pad? The buttons on the screen follow the one you hold (PlayStation, Nintendo, retro
pads…) or the names, colors and pictures you give them, and what it lacks is done by holding another
button: [Any pad](docs/controller.md#any-pad).

## Install

```bash
./scripts/macos-bundle.sh            # build and install ~/Applications/PadLab.app
./scripts/macos-service.sh install   # wake Xbox 360 clones on every plug-in (macOS)
padlab hooks install                 # Claude panel, and vibration when Claude finishes or needs you
```

Run from source:

```bash
cargo run --release                                  # the tester
cargo run --release -- --demo --tab=precision        # simulated pad (live|precision|rumble|guided|buttons|controller|usage)
cargo run --release -- --still --panel=agents       # look at the interface without using the pad
cargo run --release -- probe                         # raw axis ranges and the declared USB rate
cargo test                                           # unit tests, i18n checks included
```

Requires macOS. Input goes through gilrs (IOKit HID), rumble through Core Haptics
(GameController), and Xbox 360 clones are woken over libusb (vendored).

<details>
<summary>Windows and Linux (experimental)</summary>

The code stays portable and CI builds and tests it on Windows and Linux too, but the app has not
been tried on those systems. There, the tester (live, precision, rumble, diagnosis) and the basic
controller mode (keys, mouse, scroll through enigo; on Linux, X11) should work; the switcher, jump
mode, dictation, voice orders, pausing media, the usage tab and the menu bar are macOS only. Linux needs
`libudev-dev` plus the usual X11/Wayland and GL development packages.

</details>

Keyboard shortcuts in the app: `1`–`7` tabs · `R` reset · `Space` rumble · `D` demo · `E` export
report · `L` language.

## Design

On a Mac PadLab looks like the system's own apps: panels of real Liquid Glass (macOS 26 or later;
the older translucent material before), a translucent sidebar, San Francisco, SF Symbols and the
accent color you chose. It is always dark for now. On Windows and Linux it draws solid cards.
Materials, colors, type and controls: **[docs/design.md](docs/design.md)**.

## Languages

Spanish (default) and English — **ES · EN** at the bottom of the sidebar or `L` switches every text,
the menu bar included. Texts live in `locales/<lang>/<module>.json` and are read with
`t!("module.key")`; the code is English only, and `cargo test` checks both languages stay in sync.
Contributor and agent rules: [CLAUDE.md](CLAUDE.md).

## Why Xbox 360 clones need waking on macOS

Third-party Xbox 360 pads stay silent until they receive the vendor request
`bmRequestType 0xC1, bRequest 0x01, wValue 0x0100, 20 bytes`, the one Linux's xpad driver sends.
macOS' own Xbox driver binds the pad but never sends it, so the pad shows up and reports nothing.

## License

Code: MIT. Bundled fonts: Inter and JetBrains Mono under the SIL Open Font License
(`assets/fonts/OFL-*.txt`). The icon is drawn by `scripts/make-icon.swift`.
