# PadLab

A native, cross-platform gamepad tester written in Rust ([egui](https://github.com/emilk/egui) +
[gilrs](https://gitlab.com/gilrs-project/gilrs)). It measures what browser testers cannot: raw,
unfiltered stick values and the real input rate.

![icon](assets/icon/icon-256.png)

## What it shows

- **En vivo**: a vector controller lit by what you press (tested controls keep a green rim), a
  17-button checklist with press counts, trigger meters with peak markers and a timed event stream.
- **Precisión**, from raw values (no deadzone, no jitter filter):
  - **Borde**: whether the stick reaches the rim at every angle (72 sectors); a dead spot fails.
  - **Forma de salida**: round or square output and its distance from a circle (informative: many
    pads, clones especially, report a square and that is not a defect).
  - **Drift en reposo** with a suggested deadzone, **resolution** per axis (e.g. 256 steps = 8 bits).
  - **Trigger travel** and the **input rate**: the highest sustained Hz measured plus the polling
    rate the pad declares over USB.
- **Vibración**: eight patterns (tap, pulse, double, heartbeat, ramp, engine, impact, alarm) with
  waveforms and a live playhead, motor and strength selection, and triggers driving the motors.
- **Diagnóstico**: a guided test, one step at a time (buttons with the next one glowing on the
  controller, triggers, stick rims, rest drift, rumble you confirm), ending in a verdict and a
  Markdown report exported to Downloads.
- **Mando**: the pad drives the computer, even with another app in front. Profiles «Claude Code +
  Orca» (A Enter, B Esc, X macOS dictation, Y Claude Code voice on/off — it holds Space with key repeat, like
  holding it on the keyboard, and the pad rumbles once to start and twice to stop; LT+Y option 1, d-pad arrows, LB Shift+Tab, RB Tab,
  Menu `/`, View Esc Esc; holding LT gives macOS Voice Control on/off (LT+X, ⌥⌘F5 —
  tick Voice Control in Accessibility → Shortcut), copy (LT+Menu), paste, Ctrl+C, page up/down, tab and app
  switching) and «Solo mouse». Right stick moves the mouse, left stick scrolls, RT clicks and
  drags, View + Menu toggles it from the pad. macOS asks for the Accessibility permission. For X,
  set the macOS Dictation shortcut to ⌃⌥D (System Settings → Keyboard → Dictation → Shortcut →
  Customize): macOS ignores a synthetic Fn double tap, but a custom shortcut works in every app.
  **Switcher** (both profiles): hold LB until the panel shows; it then stays open on its own. It
  lists the open apps with their icons, most recent first (it starts on the previous one, like
  ⌘Tab), and what each holds. Left stick or d-pad ↑↓ moves; A enters an app — browser tabs for
  Brave, Edge, Chrome, Arc and Safari (grouped by window), terminals and worktrees for Orca,
  windows for the rest — and, inside, A goes there; B goes back, and at the top closes; Y goes
  straight to the selected app; LB closes. A quick tap on LB still sends its key. The first time a
  browser's tabs are read macOS asks for Automation permission for that browser.
  `padlab --picker` opens the panel without the pad, to look at it.
  **Jump mode** (R3, both profiles; right click moved to L3): the d-pad jumps the cursor to the
  nearest clickable element in that direction — buttons, links, fields, tabs and the clickable rows
  of web and Electron apps (Orca, Teams, browsers), read from the front window's Accessibility tree
  — with a frame around it; A clicks, B or R3 leaves. The right stick still moves the cursor
  freely. `padlab --jump` turns it on without the pad.
- A **health score** over what has been measured so far; hover it for the checklist (passed,
  failed, pending and what to do).
- Press ripples, toasts, an empty state with a one-click demo, and keyboard shortcuts:
  `1`–`5` tabs, `R` reset, `Space` play rumble, `D` demo, `E` export report.

| | macOS | Windows | Linux |
|---|---|---|---|
| Input | gilrs (IOKit HID) | gilrs (XInput / WGI) | gilrs (evdev) |
| Rumble | Core Haptics via GameController (objc2) | gilrs force feedback | gilrs force feedback |
| Wake Xbox 360 clones (045e:028e) | `wake` / `daemon` (libusb) | not needed | not needed (xpad) |

## Use

```bash
cargo run --release                          # the tester
cargo run --release -- --demo                # simulated pad, no hardware (--tab=precision|rumble|guided|mando)
cargo run --release -- probe                 # print raw axis ranges and the declared USB rate
cargo run --release -- wake                  # send the init request once (macOS clones)
./scripts/macos-bundle.sh                    # install ~/Applications/PadLab.app
./scripts/macos-service.sh install           # wake clones on every plug-in, at login
cargo test                                   # analysis and rumble unit tests
```

Linux needs `libudev-dev` (plus the usual X11/Wayland and GL development packages). libusb is
vendored. CI builds and tests on macOS, Windows and Linux.

## Why Xbox 360 clones need waking on macOS

Third-party Xbox 360 pads stay silent until they receive the vendor request
`bmRequestType 0xC1, bRequest 0x01, wValue 0x0100, 20 bytes`, the one Linux's xpad driver sends.
macOS' own Xbox driver binds the pad but never sends it, so the pad shows up and reports nothing.

## License

Code: MIT. Fonts: Inter and JetBrains Mono under the SIL Open Font License
(`assets/fonts/OFL-*.txt`). The icon is drawn by `scripts/make-icon.swift`.
