# Controller mode

[← README](../README.md)

The pad drives the computer, even with another app in front. Turn it on in the **Controller** tab
or with **View + Menu** on the pad. macOS asks for the Accessibility permission.

## Profiles and buttons

Two profiles ship with the app: **Claude Code + Orca** and **Mouse only**. In both, the right
stick moves the mouse, the left stick scrolls, RT clicks and drags, and View + Menu toggles the
mode from the pad.

**Claude Code + Orca**

| Button | Action |
|---|---|
| A / B | Enter / Esc |
| X | macOS Dictation. In Orca, a quick double X sends Ctrl+X instead, which removes the selected session in Claude Code's session list. |
| Y | Claude Code voice on/off (see below) |
| D-pad | Arrows |
| LB / RB | Shift+Tab / Tab |
| Menu / View | `/` / Esc Esc |
| LT + Y | Option 1 |
| LT + X | macOS Voice Control on/off (⌥⌘F5 — tick Voice Control in Accessibility → Shortcut) |
| LT + … | Copy (LT+Menu), paste, Ctrl+C, page up/down, tab and app switching |

**Y · Claude Code voice.** Y holds Space with key repeat, like holding it on the keyboard; the pad
rumbles once to start and twice to stop. Like macOS Dictation it pauses what is playing — only
media apps (browsers, Music, Spotify, QuickTime, VLC…) that Core Audio reports as sounding, never
calls — with the play/pause key, and resumes it when you stop unless you pressed play yourself
meanwhile (switch «Pause music while you talk with Y»; `padlab media [on]` checks it).

**X · macOS Dictation.** Set the Dictation shortcut to ⌃⌥D (System Settings → Keyboard →
Dictation → Shortcut → Customize): macOS ignores a synthetic Fn double tap, but a custom shortcut
works in every app.

## Switcher

In both profiles, hold LB until the panel shows; it then stays open on its own. It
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

## Jump mode

R3 in both profiles (right click moved to L3): the d-pad jumps the cursor to the
nearest clickable element in that direction — buttons, links, fields, tabs and the clickable rows
of web and Electron apps (Orca, Teams, browsers), read from the front window's Accessibility tree
— with a frame around it; A clicks, B or R3 leaves. The right stick still moves the cursor
freely. `padlab --jump` turns it on without the pad.

## Editable button map

Click any row of the map to change what that button does — a key or
shortcut (pick modifiers and key, or capture it from the keyboard), a key sequence, a text to
type (optionally followed by Enter), a mouse click, app or window switching, jump mode, Claude
voice, macOS Dictation or Voice Control — and the label shown for it; «+ Añadir botón» binds a
free button, in either layer. Profiles can be duplicated, renamed, deleted and reset to the
factory map. Everything is saved to `~/Library/Application Support/PadLab/profiles.json`
(readable JSON; «Abrir JSON» opens it, and edits made by hand are picked up within a second). LT
stays the layer key, holding LB still opens the switcher and View + Menu still toggle the mode.

## On-screen label

Optional: each button shows what it did in a small label at the top right
of the screen for a second. `padlab --hud` shows it without the pad.

## Vibration from Claude Code

Optional: two long full-strength pulses when Claude finishes a turn, three shorter ones when it
needs an answer (a permission or a question). «Conectar con Claude Code» — or
`padlab hooks install` — adds `padlab notify stop|notification|prompt` to the `Stop`,
`Notification` and `UserPromptSubmit` hooks of every Claude Code configuration in the home folder (`~/.claude`, `~/.claude-*`), keeping
the rest of the file and a one-time `settings.json.padlab-backup`; `padlab hooks uninstall`
removes them. The hook hands the event to the running app through a Unix socket and returns at
once; with PadLab closed it does nothing. The reminder Claude sends after a minute idle does not
vibrate (the end of the turn already did).

## Menu bar (macOS)

a pad icon with the controller mode, on-screen label and Claude vibration switches,
«Abrir PadLab», «Abrir al iniciar sesión» and «Salir». Closing the window keeps PadLab running
in the menu bar (no Dock icon) so the pad keeps working; «Abrir al iniciar sesión» adds a
LaunchAgent (`~/Library/LaunchAgents/local.padlab.login.plist`) that opens it in the background
(`--background`: menu bar only) when you log in.
