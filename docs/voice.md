# Voice orders

Tell the Mac what to do, from any app (macOS only). **Y writes what you say; X does what you say.**

![Voice](screenshots/voice.png)

| Button | Does |
|---|---|
| X | Starts to listen, with a bar at the bottom of the screen that shows what it hears |
| X again | Does it. The bar says what was done, or what was not understood |
| B | Cancels |
| A | Says yes when it asks |

In the Claude panel X keeps its own use, and in Orca two quick X still remove the selected session, so
there a single X takes a moment.

## What can be said

In Spanish or in English, as you would say it:

| For | Say |
|---|---|
| Windows | «Full screen», «leave full screen», «maximize», «to the left», «minimize Edge», «restore Word», «close this window», «close the tab» |
| Browser tabs | «Go to the YouTube tab», «go to my email», «next tab», «the third tab», «open a new tab», «open YouTube», «close the GitHub tabs», «close the other tabs», «close all the tabs and leave only the YouTube one», «reopen the tab», «reload», «go back», «put the Netflix tab on the TV», «search for flights to Cartagena» |
| Many windows of an app | «Merge the Edge windows», «join them in one window» |
| Apps | «Open Spotify», «switch to Orca», «close Word», «hide Notes», «show the desktop», «show everything», «close everything but Edge» |
| Screens | «Edge on the TV and Brave on the Mac», «Edge and Brave on the TV» (half of it each), «Edge full screen on the TV», «everything to the Mac», «swap the windows» |
| System | «Turn the volume up» (a little, a lot, 20, to 80), «volume at 50», «mute», «sound on», «turn the volume of the TV down», «pause the music», «play», «next song», «screenshot» (it is copied), «screenshot of the window», «lock the Mac» |

- With no name, it is for the window in front.
- Several go in one phrase: «open Spotify, minimize Word and turn the volume up». They are done in
  order, up to the first one that cannot be done.
- An app is named by its whole name or a part that is only its own («Edge», «Visual Studio»). Placing a
  window opens its app if it was closed.
- A tab is found by its title or its site, in all the windows of the browsers that are open (Safari and the
  Chromium ones), wherever you are. «Take me to…» looks first for an app with that name. A known site that
  is not open is opened. The titles are compared in PadLab, not sent.
- Merging moves the tabs with the browser's own menu, so the pages stay as they were. Private windows and
  those of another profile stay apart. In other apps it is done when they have «Merge All Windows».
- When the TV has to have its own windows and is mirroring the Mac, PadLab extends the screen first.

## What it takes care of

- **All or nothing.** If a word is not known, nothing is done, and the bar says which one.
- **Closing asks the app to quit**, as ⌘Q does: it can offer to save, and it is never forced.
- **Closing several apps, windows or tabs at once asks first**, with their names: A for yes, B for no. The
  question goes away by itself after 15 seconds. «Close everything» leaves Finder and PadLab open.

Claude only writes down what is said, as with Y: it needs Claude Code signed in, and the network. What
to do is understood in PadLab, without asking Claude. Moving windows needs the Accessibility permission.

The «Voice» tab (key 9) turns it on and off, and lists the last orders and how they went; they are not
saved. The button is in the «Controller» tab, as any other: the action is «Voice order for the Mac».

## Checking it

`padlab --demo --tab=voice` shows the tab with samples, and `padlab --order=listening` (`asks`, `done`,
`failed`) the bar. `PADLAB_SAY="Minimize Notes|Restore Notes" cargo test -- --ignored does_real_orders
--nocapture` does it for real, but for what closes several things.
