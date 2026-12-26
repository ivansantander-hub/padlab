# TV control

Controls a TV on the same network from the panel, with the pad. It comes **off**: turn it on in the
«TV control» tab (key 8). Off, PadLab does not look for the TV nor talk to it; on, it only does when
you open its part of the panel or press something there.

![TV](screenshots/tv.png)

## With the pad

LB twice opens the panel and LT goes to the TV; RT comes back.

| Button | Does |
|---|---|
| ↑ ↓ | Choose a row |
| ← → | Volume. On YouTube, the previous and the next video; on a file you sent, 30 seconds back and ahead |
| A | Does the row: pause or go on, open or close an app, choose a file… |
| Y | Say what to watch: the videos YouTube finds show up, and A puts one on the TV. On the rows of the Mac's screen, say which window goes where |
| X | Takes off what you sent |
| B | Back |

## What it does

- **Volume.** The TV answers before it changes it and ignores orders that come together, so PadLab
  asks until the volume is where you left it. The first time, the TV may ask on its screen whether to
  allow this controller.
- **Netflix and Prime Video.** Opens and closes them (DIAL). It never signs in.
- **YouTube.** Uses the YouTube open on the TV, with its account. Link it once: on the TV, YouTube >
  Settings > Link with TV code, and those 12 digits in the panel or in the tab. YouTube has to be open
  on the TV: PadLab cannot open it on the TVs that refuse it.
- **A video, a photo or music from this computer** (DLNA). While it plays, PadLab offers that file, and
  only that one, to that TV and to no one else, and keeps the Mac awake. What the TV can play depends on
  the TV; the iPhone's HEIC photos are sent as JPEG.
- **The Mac's screen.** Puts it on the TV with AirPlay, and takes it off with the same button. macOS gives
  apps no way to do it, so PadLab presses Control Center > Screen Mirroring > the TV for you (it needs the
  Accessibility permission; without it, it opens the Displays settings). The first time the TV may show
  a code to write on the Mac.
  With it there, the sides change how it is shared, a moment after you stop at one: mirrored at the TV's
  size, mirrored at the Mac's, extended (the TV is one more screen, at the right of the Mac's), or
  extended with the TV as the main one, with the menu bar, the Dock and PadLab's panel. PadLab uses the
  last one again the next time.
- **Windows by voice.** Say what goes on each screen, in Spanish or in English, and A moves it. PadLab
  understands the phrase on the Mac, by itself; Claude only writes down what you say. For example:

  | Say | What it does |
  |---|---|
  | «Edge on the TV and Brave on the Mac» | Each one takes its whole screen; one that is there already stays as it is |
  | «Edge and Brave on the TV» | Side by side |
  | «Edge on the left», «… on the right», «… full screen», «take Edge out of full screen» | How it is seen, on the screen it is on or on the one you say |
  | «This window to the TV» | The one in front |
  | «All the windows of Edge to the TV» | All of them; otherwise, the last one you used |
  | «Edge on the TV and everything else on the Mac», «everything to the Mac» | Keep the part of the screen they take |
  | «Swap the windows» | What is on each screen goes to the other |

  An app that is closed opens first. If the screen was mirrored, it becomes extended: mirrored there is
  no other place to go. It also works with a monitor instead of the TV. It needs the Accessibility
  permission, and some apps do not take any size. What is not clear moves nothing, and the panel shows
  what it heard.

What TVs do not allow over the network is not offered: turning on or off, the arrows of the remote, the
HDMI input and mute. Tried with a Hisense with VIDAA; others with DIAL and DLNA should do the same.

## How it finds the TV

By asking the network (SSDP) from the computer's own cards, so a VPN does not get in the way, and
knowing the TV by its id: a new address does not matter. macOS asks once to let PadLab see the local
network; it can be changed in Settings > Privacy & Security > Local Network.

`tv.json`, next to the other settings and readable only by you, keeps the last TV and the ids of the
linked YouTubes: with one of those anyone could play videos on your TV.

## Checking it

`padlab --panel=tv` (`tv-screen`, `tv-found`, `tv-files`, `tv-code`, `windows`) and `padlab --demo --tab=tv` show it with
samples. `cargo test -- --ignored finds_` looks for the TVs of your network, only reading them, and
searches YouTube. `PADLAB_SAY="Notes on the TV" cargo test -- --ignored moves_real_windows` moves windows.
