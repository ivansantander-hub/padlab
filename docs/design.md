# Design

[← README](../README.md)

On a Mac, PadLab should look like one of the system's own apps. It follows Apple's
[guidelines for materials](https://developer.apple.com/design/human-interface-guidelines/materials)
and [Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass).

## Materials

| Where | Material |
|---|---|
| What floats over other apps: Claude panel, switcher, dictation, labels, jump mode | Liquid Glass (`NSGlassEffectView`, regular style). Before macOS 26, the system's HUD material |
| The main window's sidebar | The system's sidebar material (`NSVisualEffectView`) |
| The main window's content | Solid, as in the system's apps: glass is for navigation and controls, not for content |
| Bars over a picture or a shaded screen | Solid: there is nothing behind them to show |
| Windows and Linux | Solid cards |

The materials are native views under the transparent window egui draws on, so macOS decides how they
blur and draws them with its own accessibility settings. `src/app/glass.rs` holds all of it:
`glass::card` is the only way to draw a floating panel. It finds the window by its title, so **every
floating window needs a title of its own**. A light black shade over the glass keeps the secondary
texts legible over a white page.

## Colors

They live in `src/ui/theme.rs` and are the system's dark ones; a view never writes a color of its
own. Fills, lines and texts are white or black with transparency, so they work on glass and on the
window alike.

| Token | Use |
|---|---|
| `BG`, `PANEL` | The window, and a solid card where there is no material |
| `GROUP` | A group of content on the window |
| `PANEL_HI` | A control, or the row under the pointer |
| `WELL` | Something set into its surface: code, a track, a field |
| `BORDER` | Separators |
| `TEXT`, `MUTED`, `FAINT` | Main, secondary and least important text |
| `accent()` | Selections and main actions: the color chosen in System Settings |
| `GREEN`, `AMBER`, `RED`, `BLUE`, `CYAN` | States, and the pad's own A, Y, B and X buttons |

The accent is read when PadLab starts. The appearance is always dark for now, also with the Mac in
light mode.

## Type and icons

- **Font:** San Francisco, read from the system and never distributed: `theme::regular`,
  `semibold` and `heavy`; `mono` is for code and terminals only, not for figures. Elsewhere, the
  bundled Inter and JetBrains Mono.
- **Titles** are written as sentences, never in capitals.
- **Icons** are SF Symbols through `ui::symbols::symbol`. It returns false where there are none, and
  the view then draws its own mark or leaves the text alone.

## Layout and controls

- The main window has a sidebar (sections «Controller» and «Mac») with the traffic lights over it,
  and a toolbar with the section's name and the pad's state. Nothing to click goes in the toolbar: macOS
  keeps the clicks on it, to move the window. The keys, the version and the language
  are at the bottom of the sidebar.
- Buttons and segmented controls are capsules; cards have 12-point corners and floating panels 26.
  The selected row of a list is filled with the accent, without an outline.
- A panel that takes the pad is drawn on `panel_card`: an edge in the accent while the pad is for it,
  and dimmer while it is for what is behind. What can be clicked on it is told to `floating::spot`,
  in the same place where it is drawn; a `legend` does it by itself.
- Controls come from `src/ui/widgets.rs`: `card`, `pill`, `segmented`, `primary_button`,
  `ghost_button`, `slider`, `toggle`.

## When it draws

PadLab is open all day, so it draws only when something can have changed (`src/pace.rs`):

- At the speed of the screen while the pad is in use or something moves (a demo, a vibration, a
  notice), and in the sections that measure the pad, while it says anything.
- A few times a second otherwise, and twice a second with nothing on the screen.
- What draws something that moves by itself says so with `pace::soon`, and another thread with
  something to show at once calls `pace::wake`, or `pace::loaded` if it loaded a picture. Never ask
  for a frame every 16 ms «just in case».

## Checking a change

`--still` opens a PadLab that leaves the pad, the keyboard and Claude alone and does not take the
focus, so it can be looked at while the Mac is in use:

```bash
padlab --still --tab=usage                    # a section of the window
padlab --still --panel=agents --background    # the Claude panel, with samples
padlab --still --panel --aside --background   # dimmed, while the pad is for what is behind it
padlab --still --picker --background          # the switcher, with the real open apps
```

Look at a floating panel over a dark window **and** over a white one, and at every view in both
languages. The pictures in `docs/screenshots` use `--demo` and samples: never real conversations,
nor the names of private apps.
