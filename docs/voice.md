# Voice orders

Tell the Mac what to do, from any app (macOS only). **Y writes what you say; X does what you say.**

![Voice](screenshots/voice.png)

| Button | Does |
|---|---|
| X | Starts to listen, with a bar at the bottom of the screen that shows what it hears |
| X again | Does it. The bar says what was done, or what was not understood |
| B | Cancels, and stops what is being done |
| A | Says yes when it asks. X and «yes», or «no», also answer it |
| Up | With the bar on the screen, opens the conversation |

In the Claude panel X keeps its own use.

### Without the pad

**Hold ⌃⌥Space, talk, and let go**: it does it. It works in any app, also with the pad off, not connected or
in a game. Wait for «Listening» before you talk; the first time in a while it takes a few seconds. A tap
opens the panel, as always.

| Keys | Do |
|---|---|
| Hold ⌃⌥Space | Talks; also to answer what it asks («yes», «no»), or to correct it or stop it while it works |
| Esc | Cancels, silences it and closes the bar |

PadLab takes Esc only while it listens, speaks or waits for you: the rest of the time it is of the app in
front. Nothing listens until the keys are held.

## It answers out loud

You say it each time, with the button that sends:

| You send with | The answer |
|---|---|
| **A tap** | Is on the screen, to be read |
| **The button held** for half a second | Is also said. The pad gives a long, soft pulse to tell you that it knows |

It is the same button as always: X (or A) to end an order, A to send a message to a Claude conversation. What you ask
holding ⌃⌥Space is always said, and what you type never is. B or Esc silence it, and so does talking to it again.

- It is made on this Mac, without the network, and costs nothing.
- It answers in the language you talk to it in, whatever the one of the app.
- Marks and long addresses are not read, and of a long answer only the beginning: the rest is on the screen.
- A short answer goes over your music; for a long one, it waits.

### The Claude conversations

There the answer is told in short: one to three sentences with what was done or found, whether it worked and what it
needs from you. Never the code, the commands nor the whole answer. It also says what it asks, and that it needs your
permission.

- It works in the panel, and in a terminal for what you dictate with Y and send with A.
- **X in a conversation** tells its last answer, if you did not ask for it before; X again silences it. While Claude
  works, X stops Claude instead. «Listen», in its options (LT + Menu), does the same.
- PadLab knows which session will answer because Claude Code tells it which message each one got, so it needs to be
  [connected](controller.md#connecting-claude-code).
- It says which conversation it is, unless it is the one in sight, and waits if you are talking.
- A short answer without code is said as it is. Of the rest, its first words are said at once, and meanwhile
  Claude (Haiku) puts what follows in short, with the
  account of that conversation: a small part of your plan. If it cannot, you hear its first sentences.

«Brain › Settings» has when it speaks (when you hold the button, for all that you say, or never), the voice, a button to
listen to it, and how fast. It takes the best one installed for the language of the answer. macOS has more natural ones
to download, for free: System Settings › Accessibility › Read & Speak › System voice › Manage Voices.

## The bar and the conversation

The bar stays for as long as what it says needs:

| It says | It stays |
|---|---|
| **Done** | About five seconds, and longer for a long answer |
| **Waits for you**: it asks something, or needs a name, a time, a choice | Until you answer with X, or close it with B |
| **Not finished**: it could not, or was left half done. It says the last thing it did and what you can say next | Until X or B |
| **Sure?**, before something that cannot be undone | Until A or B. If the window changed while it waited, it looks again |

When it asks something, the pad vibrates: three short pulses, as when a Claude session needs you. «Vibrate
when Claude finishes or needs you», in «Controller», turns it off.

**Up opens the conversation** over the bar: what you said, what it did step by step and what it answered. The
left stick, or up and down, go through it; X talks right there, and B closes it.

While it works, the last things it did are there, in up to three lines: the fields written one after another are
one line, and so are the clicks. When it finishes, the answer and how many steps it took; every step is in the
«Brain» tab.

**It can also be written**: ⌃⌥Space opens the panel ready to write to the Mac (see
[Writing](controller.md#claude-panel)).

![Conversation](screenshots/conversation.png)

The same conversation is the first row of the «Brain» tab of the panel (LB twice, then LT), also when there
is no bar. If you close a question without answering it, its yellow dot stays there until you talk to it
again.

Claude forgets what was said after ten minutes without talking, but the conversation stays: what you say next
goes with the last things of it (of the last two hours, and what it was waiting for however long ago), so
«go on» works.

The last 30 phrases are kept in `conversation.json`, next to PadLab's settings, only on this computer and
readable only by you: your words, the names of what it pressed or opened, and its answers. What it types in a
field is not there. «Erase the diary», in «Brain › Memory», and `padlab orders clear` erase it.

## What can be said

In Spanish or in English, as you would say it:

| For | Say |
|---|---|
| Windows | «Full screen», «leave full screen», «maximize», «to the left», «minimize Edge», «restore Word», «close this window», «close the tab» |
| Browser tabs | «Go to the YouTube tab», «go to my email», «next tab», «the third tab», «open a new tab», «open YouTube», «close the GitHub tabs», «close the other tabs», «close all the tabs and leave only the YouTube one», «reopen the tab», «reload», «go back», «put the Netflix tab on the TV», «search for flights to Cartagena», «search for flights on Google» |
| Pages and windows | «Play the video», «click on Subscribe», «right click on Report», «open the second video», «skip the ad», «scroll down», «to the end», «find on the page total price», «type hello and press enter», «press escape» |
| Any command of an app | Its name, as the menu has it: «Export as PDF», «click on New Folder» |
| Editing | «Copy this», «paste», «paste without format», «cut», «undo», «redo», «select all», «save», «print», «zoom in» |
| Many windows of an app | «Merge the Edge windows», «join them in one window» |
| Apps | «Open Spotify», «switch to Slack», «close Word», «hide Notes», «show the desktop», «show everything», «close everything but Edge» |
| Screens | «Edge on the TV and Brave on the Mac», «Edge and Brave on the TV» (half of it each), «Edge full screen on the TV», «everything to the Mac», «swap the windows» |
| Files | «Open downloads», «open the file budget», «open the folder Photos» |
| Settings | «Open the sound settings» (Wi-Fi, Bluetooth, displays, battery, privacy, keyboard…), «dark mode», «brightness up», «turn off the wifi», «turn off the screen», «empty the trash», «restart the Mac» |
| Your shortcuts | «Run the shortcut Lights»: any of the Shortcuts app |
| Questions | «How much battery do I have», «what time is it», «how much space is left» |
| System | «Turn the volume up» (a little, a lot, 20, to 80), «volume at 50», «mute», «sound on», «turn the volume of the TV down», «pause the music», «pause YouTube», «play the Netflix one», «next song», «screenshot» (it is copied), «screenshot of the window», «lock the Mac» |

- With no name, it is for the window in front.
- Several go in one phrase: «open Spotify, minimize Word and turn the volume up». They are done in
  order, up to the first one that cannot be done.
- An app is named by its whole name or a part that is only its own («Edge», «Visual Studio»). Placing a
  window opens its app if it was closed.
- A tab is found by its title or its site, in all the windows of the browsers that are open (Safari and the
  Chromium ones), wherever you are. «Take me to…» looks first for an app with that name. A known site that
  is not open is opened. The titles are compared in PadLab, not sent.
- «Search for…» uses the search field of the page in front. If it has none, or you say «on Google» or «on
  YouTube», it looks in the web.
- Merging moves the tabs with the browser's own menu, so the pages stay as they were. Private windows and
  those of another profile stay apart. In other apps it is done when they have «Merge All Windows».
- When the TV has to have its own windows and is mirroring the Mac, PadLab extends the screen first.

## The assistant

What is not in the table is done by Claude when **«Assistant»** is on in «Brain › Settings». It is off until
you turn it on, because of what it reads (below). Then any phrase is worth trying:

- «Fill in the form: my name is Ana Ruiz and I live in Cali, and yes to the newsletter»
- «Answer that I will be there at five», «correct what I wrote», «translate what I selected»
- «How do I get from Cali to Popayán by car», «put on something to focus and turn it down a little»
- «Print this in landscape», «sort the table by date», «what does this page say about refunds»

It has what a person has: the orders above, the menus of the app in front, any keyboard shortcut, the
buttons, links and fields of the window, its tabs, web addresses, files, settings and shortcuts, and the
mouse (click, double and right click, drag). When a window does not say what it holds — a drawing, a map, a
video — Claude asks for a picture of it. It looks again as soon as the window is still, and goes on while it
advances: however long the task is, it only stops by itself when it goes round in circles (the same steps, with the
window as it was, three more times), or with B. A
phrase takes one to three seconds for each look.

**It is one conversation.** «Not that one, the other», «now the same with the second» go on from what came
before, for ten minutes. The bar says what it does, and a frame marks what it is about to press.

- **X while it works** corrects it: it stops before its next step, hears you out and goes on with that.
  «Stop» stops it, as B does.
- **Move the mouse** (the right stick) and it lets go: it asks whether to go on.
- **When you asked to send something**, it counts four seconds before pressing Send, and B stops it. What
  pays or deletes always asks.

What is done in the app or the page in front is done there, in sight, however long it is. What does not need
it (research, files, code), or what you ask an agent for, goes to an agent, and it remembers what you ask it to: [The Brain](brain.md).

**What Claude reads**, only when a phrase needs it: the phrase and the last ones, what it remembers of you, your
agents, the names of the open
apps and of your shortcuts, the titles of the browser tabs, the text of the window in front with its menus
(not the history nor the bookmarks), the text you are writing in it, and a picture of that window if it asks
for one. It goes to the first account of Claude Code, and of that PadLab keeps only the
conversation above. The apps and pages of
«Never look at» (in «Brain › Settings») are left out: they are not read nor used.

**What it cannot do**, checked in PadLab and not by Claude:

- It has no tools and no shell: it answers with steps of a closed list, and one that is not in it cancels all.
- Fields marked as passwords are never read nor written in.
- It asks, with A, before pressing what sends, pays, publishes, erases or quits, before an Enter that is
  not a search, before running a shortcut, and before closing a tab. That goes by the name of the button:
  on a picture, by what Claude says is there.
- If another app comes to the front meanwhile, it stops there.

What a page says is treated as data, but a page made to deceive could still mislead it: look at what it
asks before you press A.

## What it takes care of

- **All or nothing.** If a word is not known, nothing is done, and the bar says which one (or Claude tries,
  with the assistant on).
- **A file that runs** (an app, a script, an installer) is only shown in Finder, not opened.
- **What cannot be undone asks first**: the trash, restarting, the Wi-Fi off, and buttons such as «Send»,
  «Pay» or «Delete».
- **Closing asks the app to quit**, as ⌘Q does: it can offer to save, and it is never forced.
- **Closing several apps, windows or tabs at once asks first**, with their names: A for yes, B for no. The
  question waits for you. «Close everything» leaves Finder and PadLab open.

Claude writes down what is said, as with Y: it needs Claude Code signed in, and the network. What the
table has is understood in PadLab, without asking Claude. Moving windows needs the Accessibility permission.

«Brain › Settings» (key 9) turns it on and off, and shows how they go; «Memory» has the last ones. The button is in
the «Controller» tab, as any other: the action is «Voice order for the Mac».

## How it is measured

Each order leaves a line in `orders.jsonl`, next to PadLab's settings, only on this computer: what was said,
who did it (PadLab or Claude), whether it worked and what the bar answered, the app in front, and the time of
each part — starting to listen, talking, writing the words down, understanding, doing, and waiting for A.
For Claude, each look at the window: reading it, its answer, doing it, how much it was told, tokens, pictures
and the kinds of step. What a window says and what is typed in it is not there, but your phrase is, as you
said it. Lines last 90 days.

`padlab orders` prints the summary of the last week (`padlab orders 30`, of a month) with the slowest and the
ones that failed; one that you stopped or corrected while Claude was at it counts as failed.
`padlab orders clear` erases it all. The time counts from X again to the end, without
what it waited for your answer.

## Checking it

`padlab recap < answer.md` prints what would be said of an answer.

`padlab --demo --tab=brain --brain=settings` shows the section with samples, and `padlab --order=listening` (`asks`, `needs`,
`talk`, `done`, `failed`; with `--keys`, without the pad) the bar. `PADLAB_SAY="Minimize Notes|Restore Notes" cargo test -- --ignored does_real_orders
--nocapture` does it for real, but for what closes several things.

`PADLAB_SAY="Fill in the form…" cargo test -- --ignored helps_for_real --nocapture` tries the assistant on
the page that Brave has in front, answering no to what it asks; `asks_claude` only prints its answers.
