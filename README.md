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
- **Vibración / Rumble**: eight patterns (tap, pulse, double, heartbeat, ramp, engine, impact, alarm) with
  waveforms and a live playhead, motor and strength selection, and triggers driving the motors.
- **Diagnóstico / Diagnosis**: a guided test, one step at a time (buttons with the next one glowing on the
  controller, triggers, stick rims, rest drift, rumble you confirm), ending in a verdict and a
  Markdown report exported to Downloads.
- **Mando / Controller**: the pad drives the computer, even with another app in front. Profiles «Claude Code +
  Orca» (A Enter, B Esc, X macOS dictation (in Orca a quick double X sends Ctrl+X instead, which removes the selected session in Claude Code's session list), Y Claude Code voice on/off — it holds Space with key repeat, like
  holding it on the keyboard, and the pad rumbles once to start and twice to stop; like macOS
  Dictation it pauses what is playing — only media apps (browsers, Music, Spotify, QuickTime, VLC…)
  that Core Audio reports as sounding, never calls — with the play/pause key and resumes it when
  you stop, unless you pressed play yourself meanwhile (switch «Pausar la música mientras hablas
  con Y»; `padlab media [on]` checks it); LT+Y option 1, d-pad arrows, LB Shift+Tab, RB Tab,
  Menu `/`, View Esc Esc; holding LT gives macOS Voice Control on/off (LT+X, ⌥⌘F5 —
  tick Voice Control in Accessibility → Shortcut), copy (LT+Menu), paste, Ctrl+C, page up/down, tab and app
  switching) and «Solo mouse». Right stick moves the mouse, left stick scrolls, RT clicks and
  drags, View + Menu toggles it from the pad. macOS asks for the Accessibility permission. For X,
  set the macOS Dictation shortcut to ⌃⌥D (System Settings → Keyboard → Dictation → Shortcut →
  Customize): macOS ignores a synthetic Fn double tap, but a custom shortcut works in every app.
  **Switcher** (both profiles): hold LB until the panel shows; it then stays open on its own. It
  lists the open apps with their icons and what each holds, in four zones: the app in front; the
  previous one (selected, so hold and release LB to jump back, like ⌘Tab); «Frecuentes», up to six
  apps ranked by frecency — each time an app comes to the front it gains a point and points halve
  every week (`~/Library/Application Support/PadLab/usage.json`) — re-ranked at most once an hour
  so their places stay put; and «Otras», most recently used first. An app where a Claude Code
  session finished or waits for you shows «Claude terminó» / «Claude te espera» (found through the
  hook's parent processes, so it works in any terminal app); in Orca the exact terminal is marked,
  listed first and selected on entering. The mark goes away when you write to Claude again
  (`UserPromptSubmit` hook) or pick that terminal. Left stick or d-pad ↑↓ moves; A enters an app — browser tabs for
  Brave, Edge, Chrome, Arc and Safari (grouped by window), terminals and worktrees for Orca,
  windows for the rest — and, inside, A goes there; B goes back, and at the top closes; Y goes
  straight to the selected app; LB closes. **X closes the selection** — the app (asked to quit, so
  it can offer to save), a window (its close button), a browser tab or an Orca terminal — on a
  second X within 3 seconds (the selection turns red; B or any move cancels); the panel stays open
  to close more. Worktrees are not closed from here, and PadLab never closes itself.
  Below the open apps come **the installed apps that are not open** («Para abrir»): first the
  ones you used lately (by the same frecency), then all of them from A to Z (from `/Applications`,
  `/System/Applications` and `~/Applications`, helpers without windows left out). A opens one;
  LT and RT jump by zone and, among the A–Z list, by letter (shown big beside the list).
  Left on the d-pad (or stick) among them opens a letter grid: move, A goes to that letter, B
  closes it.
  `padlab --picker-open` and `--picker-letters` show that part of the panel without the pad.
  A quick tap on LB still sends its key. The first time a
  browser's tabs are read macOS asks for Automation permission for that browser.
  `padlab --picker` opens the panel without the pad, to look at it.
  **Jump mode** (R3, both profiles; right click moved to L3): the d-pad jumps the cursor to the
  nearest clickable element in that direction — buttons, links, fields, tabs and the clickable rows
  of web and Electron apps (Orca, Teams, browsers), read from the front window's Accessibility tree
  — with a frame around it; A clicks, B or R3 leaves. The right stick still moves the cursor
  freely. `padlab --jump` turns it on without the pad.
  **Editable button map**: click any row of the map to change what that button does — a key or
  shortcut (pick modifiers and key, or capture it from the keyboard), a key sequence, a text to
  type (optionally followed by Enter), a mouse click, app or window switching, jump mode, Claude
  voice, macOS Dictation or Voice Control — and the label shown for it; «+ Añadir botón» binds a
  free button, in either layer. Profiles can be duplicated, renamed, deleted and reset to the
  factory map. Everything is saved to `~/Library/Application Support/PadLab/profiles.json`
  (readable JSON; «Abrir JSON» opens it, and edits made by hand are picked up within a second). LT
  stays the layer key, holding LB still opens the switcher and View + Menu still toggle the mode.
  **On-screen label** (optional): each button shows what it did in a small label at the top right
  of the screen for a second. `padlab --hud` shows it without the pad.
  **Vibration from Claude Code** (optional): two long full-strength pulses when Claude finishes a turn, three shorter ones when it
  needs an answer (a permission or a question). «Conectar con Claude Code» — or
  `padlab hooks install` — adds `padlab notify stop|notification|prompt` to the `Stop`,
  `Notification` and `UserPromptSubmit` hooks of every Claude Code configuration in the home folder (`~/.claude`, `~/.claude-*`), keeping
  the rest of the file and a one-time `settings.json.padlab-backup`; `padlab hooks uninstall`
  removes them. The hook hands the event to the running app through a Unix socket and returns at
  once; with PadLab closed it does nothing. The reminder Claude sends after a minute idle does not
  vibrate (the end of the turn already did).
- **Menu bar** (macOS): a pad icon with the controller mode, on-screen label and Claude vibration switches,
  «Abrir PadLab», «Abrir al iniciar sesión» and «Salir». Closing the window keeps PadLab running
  in the menu bar (no Dock icon) so the pad keeps working; «Abrir al iniciar sesión» adds a
  LaunchAgent (`~/Library/LaunchAgents/local.padlab.login.plist`) that opens it in the background
  (`--background`: menu bar only) when you log in.
- **Uso** tab: how much of the day goes through the keyboard, the trackpad, the mouse, the pad and
  Claude's voice (today, week or month), and whether the pad is taking over. Only physical input
  counts: a listen-only event tap (Input Monitoring) drops every event PadLab posts itself, so
  what the pad types never shows up as keyboard; without the permission it falls back to macOS's
  time since the last key or mouse event while the pad is quiet. Trackpad and mouse are told
  apart by what is plugged in (and, with both, by trackpad touches). Time is active time: the
  pause after an input belongs to its device for at most 10 seconds, so a brief touch while
  reading or in a call counts for seconds, not minutes; pointer twitches under 3 px are ignored.
  Voice is the time Claude's voice is on (Y) plus macOS Dictation started with X, which counts
  while the microphone is in use (only whether it is in use is read, never the sound). It shows the split, **hand switches per hour** between keyboard and
  pointer (each costs ~0.4 s, KLM homing) against a baseline set by the first 7 days with real use,
  the time the pad saved (Keystroke-Level Model estimate), the pad's share this week against the
  last, a 30-day trend with its 7-day average, the apps with the most use (flagging those still
  driven mostly by the pointer) and the pad actions used most. Time with PadLab's own window in front
  is not counted (that is testing, not daily use). Only counts and seconds per day and
  app are kept, never which key, in `~/Library/Application Support/PadLab/activity.json`. The
  menu bar shows today's line («Hoy: 17 % con control · 38 cambios de mano/h»).
- A **health score** over what has been measured so far; hover it for the checklist (passed,
  failed, pending and what to do).
- Press ripples, toasts, an empty state with a one-click demo, and keyboard shortcuts:
  `1`–`6` tabs, `R` reset, `Space` play rumble, `D` demo, `E` export report.

| | macOS | Windows | Linux |
|---|---|---|---|
| Input | gilrs (IOKit HID) | gilrs (XInput / WGI) | gilrs (evdev) |
| Rumble | Core Haptics via GameController (objc2) | gilrs force feedback | gilrs force feedback |
| Wake Xbox 360 clones (045e:028e) | `wake` / `daemon` (libusb) | not needed | not needed (xpad) |

## Languages

The interface is in Spanish (default) and English: **ES · EN** at the bottom right, or the L key,
switches every text at once, the menu-bar menu included, and the choice is saved in
`preferences.json`. Texts live in `locales/<lang>/<module>.json` and are read with `t!("module.key")`
(`src/i18n.rs`); the code itself is English only. `cargo test` checks that both languages have the
same keys and placeholders and that every key the code uses exists. Settings and usage saved by
older versions (`mando.json`, Spanish labels in `profiles.json` and `activity.json`) still load.
Rules for contributors and agents: [`CLAUDE.md`](CLAUDE.md).

## Use

```bash
cargo run --release                          # the tester
cargo run --release -- --demo                # simulated pad, no hardware (--tab=precision|rumble|guided|controller|usage)
cargo run --release -- probe                 # print raw axis ranges and the declared USB rate
cargo run --release -- wake                  # send the init request once (macOS clones)
./scripts/macos-bundle.sh                    # install ~/Applications/PadLab.app
./scripts/macos-service.sh install           # wake clones on every plug-in, at login
padlab hooks install                         # vibrate when Claude Code finishes or needs you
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
