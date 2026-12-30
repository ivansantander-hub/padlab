# Controller mode

[← README](../README.md)

The pad drives the computer, even with another app in front. Turn it on in **Controller**, in the sidebar,
or with **View + Menu** on the pad. macOS asks for the Accessibility permission.

## Any pad

PadLab works with 17 controls, named after an Xbox pad: A, B, X, Y, LB, RB, LT, RT, L3, R3, View,
Menu, Home and the d-pad. Whatever pad you hold is turned into them, so everything in this guide
works the same; the screen shows the buttons yours has. **Buttons**, in the sidebar, is where it is seen
and changed.

![Buttons](screenshots/buttons.png)

**Which pad it is.** PadLab knows it by its USB numbers: PlayStation 3, 4 and 5, Switch Pro and
Switch 2 Pro, each Joy-Con, the Super Nintendo, Nintendo 64 and GameCube pads, NES, Mega Drive,
8BitDo SN30 Pro, Stadia and arcade sticks. Any other is shown as Xbox. Many generic pads say they
are Xbox's: choose what yours looks like in «Shown as». `padlab probe` prints what a pad says it is.

**Your own buttons.** Each button takes a name, a color and a picture (PNG, JPEG, WebP or GIF, or
dropped on the window). They are kept for each pad in `pads.json`; Export saves them, with the
pictures, in one file that Import reads.

**Nintendo's letters.** Its A is where Xbox has B. By default the place counts, so your fingers do
the same on every pad and the screen shows the letter that is there. «Follow the letter» changes it.

**With fewer buttons.** What a pad lacks is done with one button held, and the screen says it that way:

| Missing | Instead |
|---|---|
| LT | Hold View (Select). A tap is still View. |
| LB, RB, RT, R3 | Hold Menu (Start) and press ↑, ↓, → or ← |
| X, Y | Hold Menu (Start) and press A or B |
| View, L3 | Hold Menu (Start) and press ↓ or ↑ (another arrow if that one is taken) |
| D-pad | The left stick |
| Sticks | The d-pad moves the lists and the part of the screen to capture. The mouse does not move: use jump mode. |

So on a NES pad the Claude panel opens with Start held and ↑ twice. There L3 (right click) and
LT + View (Voice Control) have no place: give them to another button in **Controller**.

**Simulating.** «Simulate another controller» makes the pad in your hands behave like any of them:
the buttons it lacks do nothing. `--pad=nes` does it for one run, without keeping it.

The tests press every control on each of these pads, simulated from the entries of the
[SDL database](https://github.com/mdqinc/SDL_GameControllerDB) that reads them. Only the Xbox 360
pad has been tried for real.

## Profiles and buttons

Two profiles ship with the app: **Claude Code** and **Mouse only**. In both, the right
stick moves the mouse, the left stick scrolls (up and down, or sideways in wide tables), RT clicks and drags, and View + Menu toggles the
mode from the pad.

**The cursor.** How far you push the right stick is how fast it goes: a little is slow and precise,
and at the edge it goes at the speed chosen with «Mouse». Held at the edge for a moment it speeds
up, to about four times that, and crosses the screen in less than a second; easing off or turning
back calms it at once.

Near a button, a link, a field, a tab or a row, the cursor goes to it and stays: on the way when it
moves slowly, and from a little further when you let go of the stick. A longer push takes it out. A row,
a cell or a card with links or buttons inside does not pull, they do; a link of several lines is reached by its first or its last one. It
does not pull when it goes fast, while you drag, in a page of text or a canvas, or under a menu
or another window. What can be clicked is read from the window in front (macOS only), as in jump
mode. Turn it off with «Pull the cursor to the buttons nearby». `padlab jump` says how many it finds
and how long that takes.

**Claude Code**

| Button | Action |
|---|---|
| A / B | Enter / Esc |
| Y | Talk, in any app and in Claude Code (see below). Y is also the button that talks in the Claude panel. |
| X | Say what the Mac has to do, and X again does it: [Voice orders](voice.md). |
| D-pad | Arrows |
| LB / RB | Shift+Tab / Tab |
| Menu / View | `/` / Esc Esc |
| LT + Y / LT + A | Copy / paste: text, pictures and files. To select first, hold RT and move the right stick. In a terminal, a picture or files go in as their paths, which Claude Code attaches. |
| LT + RT | Screenshot, copied to paste it in any app: the right stick moves the cursor, RT held draws the part and A captures it; Y takes the window in front, X the whole screen, B cancels |
| LT + X | Erase the word before the cursor, or what is selected; hold it to keep erasing |
| LT + Menu | Option 1 |
| LT + View | macOS Voice Control on/off (⌥⌘F5 — tick Voice Control in Accessibility → Shortcut) |
| LT + … | Ctrl+C, page up/down, tab and app switching |

Hold LT for a moment and its buttons are listed at the bottom of the screen. LT + Y, A, X and RT do
the same in **Mouse only**.

**X · Orders.** Y writes what you say; X does it: «open Spotify, minimize Edge and turn the volume up».
All that can be said is in [Voice orders](voice.md) and in «Brain › Settings».

**Y · Talk.** The same everywhere: Y starts and Y ends. PadLab opens `claude` in a terminal nobody
sees (in its own empty folder, with nothing sent to it), holds Space there so Claude's own voice
listens, and shows the words at the bottom of the screen as they are heard. Y again writes the text
where the cursor is, with ⌘V, and puts back what you had copied; A writes it and presses Enter,
unless it was cut off; B cancels. The rest of the pad keeps working meanwhile. The pad rumbles once
when it starts to listen and twice when it stops.

It needs Claude Code signed in with a claude.ai account, and the network: the audio is transcribed
on Anthropic's servers. It listens in the first language of the computer; to use another one, set
`dictation_language` (as `"en"`) in `controller.json`.

Claude's voice cannot be taught new words, so PadLab corrects them: write `LearUp = lead up, leadup;
Kinema = quinema` in «Words that dictation writes wrong», in «Brain › Settings». It changes whole words
only, in Y, in X and in the panel. For one that also exists, give it company: `abre LearUp = abre liar`.

After nine and a half minutes it writes what
it has. If it is cut off, it writes what it heard.

Like macOS Dictation it pauses what is playing — only media apps (browsers, Music, Spotify,
QuickTime, VLC…) that Core Audio reports as sounding, never calls — with the play/pause key, only
when macOS has something to pause (without it, that key would open Music), and
resumes it when you stop unless you pressed play yourself meanwhile (switch «Pause music while you
talk with Y»; `padlab media [on]` checks it).

«Claude voice (hold Space)» is still an action you can give to a button: it holds Space in the
terminal in front, which only works in Claude Code's prompt.

When Claude does not answer, macOS Dictation starts instead, or always with the switch «Dictate with
Claude's voice» off. For that, set the Dictation shortcut to ⌃⌥D (System Settings → Keyboard →
Dictation → Shortcut → Customize): macOS ignores a synthetic Fn double tap, but a custom shortcut
works in every app.

The panels show over every app, also one in full screen. While PadLab's own window is open in another
desktop, macOS only allows it to apps without a Dock icon: PadLab's goes away until you are done.

## Switcher

In both profiles, hold LB until the panel shows; it then stays open on its own. It
lists the open apps with their icons and what each holds, in four zones: the app in front; the
previous one (selected, so hold and release LB to jump back, like ⌘Tab); «Frecuentes», up to six
apps ranked by frecency — each time an app comes to the front it gains a point and points halve
every week (`~/Library/Application Support/PadLab/usage.json`) — re-ranked at most once an hour
so their places stay put; and «Otras», most recently used first. An app where a Claude Code
session finished or waits for you shows «Claude terminó» / «Claude te espera» (found through the
hook's parent processes, so it works in any terminal app). The mark goes away when you write to Claude again
(`UserPromptSubmit` hook). Left stick or d-pad ↑↓ moves; A enters an app — browser tabs for
Brave, Edge, Chrome, Arc and Safari (grouped by window),
windows for the rest — and, inside, A goes there; B goes back, and at the top closes; Y goes
straight to the selected app; LB closes. **X closes the selection** — the app (asked to quit, so
it can offer to save), a window (its close button), or a browser tab — on a
second X within 3 seconds (the selection turns red; B or any move cancels); the panel stays open
to close more. PadLab never closes itself.
Below the open apps come **the installed apps that are not open** («Para abrir»): first the
ones you used lately (by the same frecency), then all of them from A to Z (from `/Applications`,
`/System/Applications` and `~/Applications`, helpers without windows left out). A opens one;
LT jumps by zone and, among the A–Z list, by letter (shown big beside the list); after the last one it
starts again.
Left on the d-pad (or stick) opens a column of letters at the left: up and down go through them and
the list follows, A or right stays there, B goes back to where you were.
`padlab --picker-open` and `--picker-letters` show that part of the panel without the pad.
A quick tap on LB still sends its key (a moment later: two taps open the Claude panel). The first time a
browser's tabs are read macOS asks for Automation permission for that browser.
`padlab --picker` opens the panel without the pad, to look at it.

## Claude panel

Tap LB twice in any app to see every Claude Code session open on this Mac — any terminal, any
number, background sessions (`claude --bg`) included, each by its title with its folder beside
it — and answer them without leaving what you
are doing. Sessions waiting for you come first (the oldest on top), then the ones that finished,
the ones working and the idle ones; a session's subagents are counted in its own row. One that
answered but left a command running is finished, with «background task» beside it. The order
does not change while the panel is open.

| Button | In the open sessions |
|---|---|
| Stick / d-pad ↑↓ | Choose a session |
| A | Open its conversation, here in the panel |
| A twice | Go to its terminal |
| Hold A | Approve what it asks, or choose the option in focus, without opening it |
| X | Reject, and Claude goes on another way. When it asks nothing, X twice closes the agent. In a conversation at rest: [hear its last answer](voice.md#the-claude-conversations) in short; again, silence it |
| Y | Answer by voice. A pending request is set aside (rejected) first |
| ← → | Options of a question; otherwise, show one [space](#spaces) only. In a conversation: its links, code and pictures |
| RB | Next session that waits for you |
| LT | From tab to tab, to the left: open sessions, [the Brain](brain.md) when the assistant is on, history, and [the TV](tv.md) when it is on |
| RT | Clicks on what the mouse is over (see [The mouse and the panels](#the-mouse-and-the-panels)) |
| LT + RT | In a conversation: a screenshot |
| LT + ← → | The panel at the left, in the middle or at the right |
| LT + Y / LT + A | In a conversation: copy Claude's last answer / paste a text, a picture or files into your message, which A sends |
| LT + X | In a conversation: your messages, to go back to one, take back one that waits or write it again |
| Menu (☰) | New agent. In a conversation: its commands |
| LT + Menu | Everything else about the conversation: hearing its last answer, its mode, model, effort and context, the code changes, running a command, a side question, a copy, its name, pinning it, its space and its scheduled tasks. In the history: move the chosen one to another space |
| View | Find a conversation by what was said in it |
| LT + View | The [spaces](#spaces): make, name and remove them |
| B / LB | Close |

**Conversation.** Shows what you and Claude said, with what it did in between, and follows it live.
↑↓ scrolls, Y talks, A approves (a moment later, in case it is the first of two), X rejects or, in a
background session that is working, stops it. Something risky (deletes, force pushes, `sudo`,
deploys…) or too long to show in full needs A held here too; in a multiple-choice question X marks
an option.

**Links, code and pictures.** The conversation is drawn as it was meant: titles, lists, tables, code
and pictures, both the ones you sent and the last ones Claude looked at. ← → choose what can be used
in it, starting with what is in view; so does A, or pointing at it with the mouse. Then A (or RT, as
a click, if you pointed at it) does what fits: opens a link in the browser, reads a
file here (Y copies it, X shows it in its folder; what is not text only shows in its folder, and is
never run), copies a block of code whole, or enlarges a picture. LT + Y
copies what is in focus; with nothing in focus, Claude's whole last answer. While a link is in
focus its real address is shown, whatever its text says. B lets go. Pictures on the web are not
downloaded: they open in the browser. In a picture, RT and LT zoom, the left stick moves over it,
A switches between whole and double, ← → go to the others and Y copies it. Opening something outside
closes the panel, which would cover it. ↑↓ also scroll while you talk. While Claude works, the
last line says the step it is in, and what you are reading further up stays in place. Pictures are
kept as screenshots are: in a folder only you can read, for a day.

**What Claude did.** Between two messages, a card says how many files it edited and commands it ran,
with the last three: green if it went well, red if it failed (with the last line of its error) and
blue while it runs. A on it opens them all: each command with what it answered, and each edit with the
lines added and removed. Long answers keep their end.

**How it is set.** Under the title: what Claude may do without asking, its model and effort, how full
its context is (in amber from 80%, close to being summed up), its branch, and its last pull request
with how its checks went. Claude Code writes the model and the effort with each answer, so a change
shows with the next one.

**More about it.** LT + Menu lists what can be done with the conversation; B goes back a step.

- *Permission mode*: manual, accept edits, plan or auto, as Shift+Tab does. The one that asks nothing
  is not offered.
- *Effort*, *model*, and *summing up* to free context (`/effort`, `/model`, `/compact`).
- *Code changes*: what its branch has that the main one does not, committed or not; in the main
  branch, what is not committed. Also while it asks for permission, to read before approving. ← →
  go from file to file.
- *Run a command*: the last ones Claude ran there, those of the project (`package.json`, Cargo, Go,
  pytest, Makefile) and Git's. What it answers shows live: X stops it, B leaves it running (a notice
  says when it ends), and once it ends A writes the end of the result in your message, and A sends it. The ones that upload, publish,
  delete or change a database ask to hold A; it is a list of known words, not a guarantee. It runs
  with your shell's `PATH`, without a keyboard: one that asks something fails.
- *Its pull requests*, opened in the browser. The checks are asked to GitHub with `gh`, if you use
  it; for GitLab only the number is shown.
- *Side question*: asked by voice (`/btw`); Claude answers it without stopping or keeping it in the
  conversation.
- *Copy the conversation* (`/fork`) to try another way: the copy opens. Both work in the same folder.
- *Rename* it, by voice, and *pin* it: it goes to the top of the list, after what waits for you, and
  Claude Code keeps it running. The pins are Claude Code's own (Ctrl+T in `claude agents`).
- *Move to another space*: see [Spaces](#spaces).
- *Scheduled tasks*: those of every open conversation, which last as long as it does, and those of
  Claude's desktop app. A does one now; another is scheduled by saying what and how often (`/loop`).
  The ones that run in the cloud are not kept on this computer: they open in claude.ai.

A session that asks something, or runs in a terminal of its own, only offers what does not need to
write in it.

**What it asks.** Permissions and questions arrive through Claude Code's hooks. The few that do not
(some safety checks, or a hook that was cut off) are read from the session itself, a moment after you
open its conversation: up and down choose, A answers and B leaves it for later, unanswered. This
works for background sessions; one that runs in a terminal of its own is answered there.

**Your messages.** LT + X in a conversation lists what you wrote: what waits because Claude is still
working, what you said in this conversation, and what you wrote before in the same folder.

- *Go back* (A on one of this conversation): correct it and go on from there, with or without undoing
  the files; undo only the files; or sum up what came after it, or before. The message opens to be
  corrected, by voice or erasing words, and **nothing changes until you send it**; B leaves
  everything as it was. PadLab uses Claude Code's own `/rewind`, so only the files Claude edited come
  back, whole; what its commands did stays. Claude has to be at rest: X stops it.
- *Take back* (A on one that waits): Claude no longer reads it. Correct it and send it again, or
  discard it with B. If several wait they come together, as in the terminal.
- *Write it again* (Y, or A on an old one): it opens in your message, and A sends it.

What you went back from stays in Claude Code's file, but it is not shown here. This works for
background sessions.

**Subagents.** While they run, those of a workflow included, they are listed at the end of the
conversation with their task, their kind, for how long and the step they are in. Afterwards each one
stays as a card where Claude started it, with how long it took and whether it finished. They are chosen as links are: A
opens the subagent's own conversation, live, and B goes back; LT + Y copies its answer.

**Commands.** ☰ in a conversation lists Claude Code's «/» commands, your skills and plugins
included: first the ones you use most (the switcher's frecency, over what you typed in every
account), then all from A to Z, with the same column of letters. A runs one and its answer shows in
the conversation; Y adds words to it by voice. `/model` shows its options; the one you choose is
also the default for new sessions, as in Claude Code. The ones with a menu of their own
(`/usage`, `/mcp`, `/config`…) show it here, as it is in the terminal: the stick or the d-pad are the
arrows, A is Enter, X Space, RB Tab, LT and RT a page (RT over its buttons clicks them), LT + A pastes, and B Esc, which closes it.
LB hides the panel and leaves the menu open: LB twice comes back to it. When a menu asks you to
authorize something in the browser (`/login`, `/mcp`), the panel hides by itself, a notice says how
to come back, and another one when the browser is done. A menu nobody comes back to is closed after
15 minutes.

**Screenshots.** LT + RT in a conversation takes the window behind, the whole screen, a part of it, or the
last screenshot you saved. To choose a part, use it as a mouse: the right stick moves the cursor and
RT held draws the area (the left stick moves it); A takes it. The picture stays attached: Y talks
about it, A sends it alone, X removes it. macOS asks once for the Screen Recording permission. They
are kept in a temporary folder only you can read and deleted a day later.

Commands and screenshots need a background session (the ones started here are). One that runs in a
terminal is used there.

**History.** The latest 150 conversations of every account, by day: A reads one, Y goes on with it
by voice, in the space and folder where it was, and RB jumps to the next day. Closing an agent
keeps its conversation there. X hides a conversation with the mark Ctrl+E leaves in `/resume`, so it
is archived there too, and on a hidden one it brings it back. LT + X shows the
hidden ones: the archived, and the background ones that are no longer in the list of `claude agents`
(Ctrl+X twice). Going on with one brings it back. What was archived in claude.ai is not known here.

**Search.** View, in the open sessions or the history, listens to a few words and lists the
conversations, open or past, of every account where one message has them all, in any order and with
or without accents, with that part of it. A opens one, Y goes on with it, and B lets the search go.
Nothing leaves the computer except your voice, which Claude writes down.

**New agent.** Choose a folder, say what you want and A starts it in the background
(`claude --bg`). The folders where you used Claude Code are listed by themselves, each with the
space used there last (← → changes it, and it is remembered). «Add a folder» browses your disk:
→ goes in, ← goes up, A adds. X twice takes a folder off the list; nothing is deleted. When you
send something to a folder for the first time, Claude asks whether you trust it, and the panel asks you. If the new agent stops on
a question before it starts, the panel shows that question too: ↑ ↓ moves, A chooses, B leaves it for
later. It may be the same one about trust: another app that uses Claude Code can keep its own list of
trusted folders. One that does not start in half a minute is said, instead of waiting forever.

<a id="spaces"></a>
**Spaces.** They keep the conversations apart: work, home, a project. Each has a name, an icon and
the Claude account its conversations use, and several may share an account. ← → in the lists shows
one only, and when they do not all fit at the top, the chosen one is shown between arrows. There is
one from the start for each Claude Code configuration (`~/.claude`, and any `~/.claude-*` used with
`CLAUDE_CONFIG_DIR`); with a single space they are not shown.

![Spaces](screenshots/spaces.png)

LT + View, or the four squares at the top, lists them:

- *New space*: choose one of your accounts and write its name, or say it with Y. With *another Claude
  account*, PadLab makes its configuration folder and opens Claude Code in Terminal, where you sign
  in.
- A on one renames it, changes its icon (← →) or removes it, holding A. **Its conversations are never
  deleted**: they go to another space of the same account, or, if it was the only one, they are not
  listed until you make another with that account. The account of a space does not change: make
  another space and move what you want.

To move a conversation, open or past: LT + Menu, *Move to another space*. The one of an agent of
[the brain](brain.md#seeing-them) goes to a space with LT + Menu too.

- With the same account it moves at once: only where it is listed changes, also in a terminal.
- To another account, hold A. PadLab closes it, copies the whole conversation to that account and
  archives the one that was here, so nothing is lost and it can come back. It says before which
  account gets it, and warns when a company's account is on either side: its administrators may read
  what is in it, and what is the company's would leave it. It has to be at rest, and not open in a
  terminal.
- There, Claude Code goes on with it as a new conversation (`--fork-session`), because another
  account started it, and the copy it came from is archived. If that account had not used the folder,
  Claude asks whether you trust it. The files of the project do not move, and going back to how they
  were before a message made in the other account is not possible.
- If the same conversation went on by its side in both accounts, it is not moved: neither takes the
  place of the other.

The spaces are saved in `claude.json`, in PadLab's settings folder (`~/Library/Application
Support/PadLab`).

**Talking.** With a background session you never leave the panel: Y listens, and what you say appears in the
box at the bottom as Claude writes it down. Y again ends it, and **the text stays in the box with the
keyboard ready, to correct a word without saying it all again**. Then A or Enter sends it, Y adds more, X erases
the last word, LT + A pastes what you copied and B takes away what you just said (what you had written, or
corrected by hand, stays). A while you talk ends it and sends it at once, without looking. It is the same for a
new agent, a task for the Brain, a search or a video. PadLab listens in a terminal nobody sees with Claude's own
voice, so `voice` must be on in Claude Code; `padlab talk <pid>` checks it. A
session that runs in an ordinary terminal comes to the front instead: Y stops, and A sends and
takes you back to the app you were in.

Opening the panel, or talking anywhere, keeps an empty Claude prompt ready for 15 minutes (about 200
MB of memory), so the next time it does not have to start. The microphone is off until you press the
button.

**Writing.** Everything Y says can also be written, with the keyboard of the Mac:

![Writing](screenshots/writing.png)

- **With the panel open and lit, just start writing**, or click the box at the bottom. It says who it is
  for: the conversation in front (open, past or a new agent), an agent of the Brain, the search, the
  name of a video. **Tab** changes it: something for the Mac, as with X; a task for a new agent; or a
  search in the conversations.
- **⌃⌥Space opens the panel ready to write from any app**, also with the pad off or not connected, and
  closes it. If an order of X waits for you, what you write is for it. Another shortcut is chosen in
  «Controller» → «Write».
- **Held, the same keys talk to the Mac**, as X does: let go and it is done, and it answers out loud. See
  [Without the pad](voice.md#without-the-pad).
- **What the session had in its prompt, not sent, does not stop you.** Your message goes first, and that
  draft moves to the box, to be sent or discarded with B: it is often a message that was interrupted
  before Claude answered. One with pictures or a long pasted text stays in the session, and is
  there again after your message.

| Key | With something written | With nothing written |
|---|---|---|
| Enter | Sends it | As A; but it never allows what a conversation asks: that is A, or a click on its button |
| Shift + Enter | New line | New line |
| Esc | Leaves it there for later | As B |
| Tab | Changes who it is for | The same |
| ↑ ↓, Page Up, Page Down | Move in the text | Move in the panel |
| ⌘V | Pastes text; files and pictures go in as their path | The same |

The pad goes on working: **Y adds what you say to what is written**, X erases the last word, A sends it and
B leaves it. If you touch the keyboard while you talk, it stops listening and the last words go after what
you write. What is not sent waits there while PadLab is open, one text per conversation, and one that
could not be sent comes back. When you finish, the keyboard goes back to the app that had it.

PadLab looks at the keys only while the panel is open, has the pad and has something to write in, and only
until the first letter: then its window has the keyboard, as any other. Password fields are never seen.
`padlab --panel=write` shows it.

The question also stays in Claude's own terminal, and whichever answers first wins. A is ignored
for a moment when a new request appears, so a press meant for the previous one never approves it.
The risk check is a list of known commands, not a guarantee: read what you approve. When a session
has waited a few seconds, a small notice says which one («LB LB» to answer).

It works with Claude Code's hooks (connect them as described below), which carry each request and
its answer through a Unix socket only your user can open; nothing leaves the Mac. With PadLab
closed or the panel unused, Claude Code behaves as always. `claude -p` and the Agent SDK are left
alone. Which sessions are open and busy comes from Claude Code's own `sessions` folder, and the
conversations from its `projects` folder; neither is documented and both could change. Going to a session shows its exact tab in Terminal and
iTerm, and its window in other apps; a background session opens in a new
window of Terminal with `claude attach`.

`padlab sessions` lists them, `padlab history` the past ones, `padlab show-session <pid>` goes to
one, and `padlab --panel` (`--panel=risky|question|done|many|empty|chat|talk|write|history|hidden|past|new|`
`dictate|trust|browse|terminal|commands|letters|models|shots|shot|menu|asked|setup|messages|ways|zone|`
`rich|link|code|picture|viewer|file|agents|steps|step|changes|run|options|modes|console|scheduled|`
`aside|spaces|space|move|search|found|tv|tv-found|tv-files|tv-code`, or the path of a saved conversation) shows the panel with samples.
With `--still` that PadLab leaves the pad, the keyboard and Claude alone and never comes to the front,
so the interface can be looked at (or captured) while the Mac is in use. How the panels are drawn is in
[design.md](design.md).
`scripts/test-claude-panel.py` checks approving, rejecting, choosing an option and answering in the
terminal against real Claude Code sessions, and `cargo test -- --ignored runs_a_real_agent` starts,
reads, runs a command, sends a picture, stops, closes and resumes an agent with your account.
`a_real_conversation_changes_account` takes one to another account and back.

## Games

While a game is in front the pad is the game's: PadLab does nothing with it, and takes it back when
you leave. Nothing to turn off. An app is a game when it says so (its category in the App Store
sense, or support for macOS' Game Mode) or is one of a few known launchers. For the others, and to
disagree, use **Treat as a game** in the menu bar: it lists the last apps you used, and what you
choose is kept in `~/Library/Application Support/PadLab/games.json`. A game inside a browser cannot be
told from any other page: turn controller mode off for it.

Over a game, Claude does not vibrate the pad, which would feel like the game: a small notice says
that a session finished or needs you. **Hold View + Menu** for a second and a half to open the Claude
panel there; close it and the pad is the game's again. A short press does nothing (elsewhere it turns
controller mode on or off). macOS does not let PadLab take the pad away from a game, so the game also
hears the buttons while the panel is open: pause it first.

## The mouse and the panels

With the Claude panel, the TV or the switcher open, the rest of the Mac can still be used: **the place
of the mouse decides**, and the right stick always moves it.

| | The mouse over the panel | The mouse anywhere else |
|---|---|---|
| Left stick | Moves the list or the conversation | Scrolls the page or app under the mouse |
| RT | Clicks on the panel: tabs, accounts, rows, links and the buttons at the bottom | Clicks and drags there, as always |
| D-pad, A, B, X, Y, LB, RB, Menu, View | The panel's | The panel's |
| The trackpad or a mouse, in the Claude panel | Clicks and scrolls the panel, however it was opened, and gives it the keyboard | Works there, as always |

- The panel has a colored edge while the stick and RT are its own, and is dimmer while they are not.
- It opens with the control, wherever the mouse was left; moving the mouse, or clicking, is what gives
  it to what is behind.
- What the mouse is on is shaded when it can be clicked: a tab, a space, a row or a button.
- Clicking elsewhere does not close it: B does.
- Clicking a session only opens its conversation. What it asks is approved with A held, or holding RT
  on that button.
- Keep the panels at one side to work beside them: LT + ← → while one is open, or «Panels» in
  **Controller**. It is remembered. At a side the conversation is narrower, up to half the screen.
- While you choose a part of the screen or look at a picture, both sticks and RT are for that. A pad
  with one stick or none cannot move the mouse, so all of it is the panel's.

## Jump mode

R3 in both profiles (right click moved to L3): the d-pad jumps the cursor to the
nearest clickable element in that direction — buttons, links, fields, tabs and the clickable rows
of web and Electron apps (Teams, browsers), read from the front window's Accessibility tree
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

## Connecting Claude Code

Optional, for the Claude panel and the vibration: two long full-strength pulses when Claude finishes a turn, three shorter ones when it
needs an answer (a permission or a question). «Conectar con Claude Code» — or
`padlab hooks install` — adds `padlab notify <event>` to the `Stop`, `Notification`,
`UserPromptSubmit`, `PermissionRequest`, `SubagentStart` and `SubagentStop` hooks of every Claude Code configuration in the home folder (`~/.claude`, `~/.claude-*`), keeping
the rest of the file and a one-time `settings.json.padlab-backup`; `padlab hooks uninstall`
removes them. The hook hands the event to the running app through a Unix socket and returns at
once — except `PermissionRequest`, which waits for an answer from the panel while Claude shows its
own question; with PadLab closed it does nothing. After updating from an older version, connect
again to add the new hooks. The reminder Claude sends after a minute idle does not
vibrate (the end of the turn already did).

Two notices never overlap: the second one waits for the first. After each one the pad is told twice more to
stop, with a touch that is not felt, because some pads miss the first time and go on vibrating. It is also told so when it connects and when PadLab
opens, in case either left in the middle of a vibration, and PadLab waits for a vibration to end before it
closes, also when the system asks it to.

## Menu bar (macOS)

A pad icon with the controller mode, on-screen label and Claude vibration switches, the apps to
treat as games,
«Abrir PadLab», «Abrir al iniciar sesión» and «Salir». Closing the window keeps PadLab running
in the menu bar (no Dock icon) so the pad keeps working; «Abrir al iniciar sesión» adds a
LaunchAgent (`~/Library/LaunchAgents/local.padlab.login.plist`) that opens it in the background
(`--background`: menu bar only) when you log in.
