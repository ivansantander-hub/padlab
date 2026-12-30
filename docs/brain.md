# The Brain

Sends agents to work while you do something else, remembers what you ask it to, and learns to use new
apps. Each agent is a Claude Code of its own, with your account and your plan.

![Brain](screenshots/brain.png)

It needs the **«Assistant»** on, in «Brain › Settings» ([Voice orders](voice.md#the-assistant)).

## Asking for something

With X, from any app, as you would tell a person. What takes a few steps is done at once on your screen;
what takes long goes to an agent:

- «Send someone to compare three hotels in Santa Marta, and I go on with this»
- «Write me a script about bees and leave it in a document»
- «Tell the hotels one that it has to have a pool», «stop the one with the photos»
- «Remember that my music is Spotify», «forget that»
- «Learn to use After Effects»

Three work at the same time (one to five, in «Settings»), and the others wait in line.

## Seeing them

- **LB twice, then LT**: the «Brain» tab of the panel. Up and down choose, A opens one, Y talks to it (in
  the list, it asks for something new), X stops it or takes away one that ended, B goes back. If an agent
  waits for you and no conversation does, the panel opens there.
  The first row is [your conversation with X](voice.md#the-bar-and-the-conversation): there X talks to it, and a
  yellow dot says that it waits for an answer of yours.
  An open one shows its whole conversation, live, as any other: the left stick or up and down scroll it, ← → go
  to its links, code, pictures and steps, A uses the one chosen, and LT + Y copies the last answer. What it
  asks stays below, where ← → choose.
- **In a corner**, for a few seconds, when something changes. The pad vibrates softly, without sound.
- **In the window**, in «Brain» (key 9), with everything each one did and answered.

![Panel](screenshots/brain-panel.png)

When an agent asks something, it shows at the bottom of the screen: A chooses, ← → change, X answers by
voice and B says no, or leaves a question for later. Nobody hurries you: after twelve seconds it waits in
the panel. The buttons are the question's only once you leave them alone for a moment, so a press meant for
something else does not answer it.

**To a space.** LT + Menu on an agent that ended or was stopped takes its conversation to the
[space](controller.md#spaces) you choose. From then on it is one of your conversations: it leaves the brain, shows up in
the history with its name, and going on with it (Y) starts it in the background, where it does not stop when PadLab
closes. It keeps all that was said, but not the brain's skills, memory nor rules: Claude Code asks for
permission as in any other. It goes on working in the brain's folder, because Claude Code resumes a conversation only
from where it started. The conversation with X and the lessons are PadLab's own, and stay.

If PadLab closes or the Mac restarts, they stop. «Go on» takes one from where it was, and telling it
something does too, also once it is done.

## Sound

X pauses what plays while you talk, and it goes on when you send it. What you ask with X can be
[answered out loud](voice.md#it-answers-out-loud); agents never speak nor open the microphone.

## Skills

![Skills](screenshots/brain-skills.png)

What an agent can do. The Brain chooses which ones each task needs. PadLab brings the browser, research,
writing, files and code; windows and music it does itself, at once. Each one has:

- **How it works**, which can be both ways:
  - *In its window*: the menus, buttons and steps that its manual teaches. The Brain follows them on your
    screen when that app, or that page in your browser, is in front.
  - *Behind the scenes*: its API, its commands, its scripts or a browser tab of its own (this one needs the
    Claude in Chrome extension). The agents use it. If it needs your session, it says so, and no agent is sent.
- **Your instructions**, which every agent that uses it follows.
- **Permission**: *only looks* changes nothing; *asks* once per task; *acts* does it alone.

Add yours with «Add a skill» or by voice («learn to use this page»): an agent reads its documentation and
learns it in every way that it teaches: Blender by its commands and by its window, Notion by its connection and
by its pages. If it comes back with only one it is asked for the other, and if it could not read how the app is
used there is no skill. Then it offers it to you. It is not added until you say yes. You can also bring one that your
Claude Code already has.

«Learn it again» brings it up to date, and keeps your instructions and permission.

### Here or apart

| What you ask | Who does it |
|---|---|
| Something in the app or page in front | The Brain, there, in sight |
| «Here», «in the window» | The Brain, there |
| «Send an agent», «meanwhile» | An agent, if the app can be used without your session |
| Research, files, code | An agent |

PadLab decides it from your words and what is in front, whatever Claude would rather do. An agent has none of
your passwords or sessions: if it runs into a sign-in it stops, does not ask for the password nor write
anything that asks for it, and gives the task back. You are asked whether to do it in your window, and from
then on that app is not given to agents.

## Memory

Four lists that you can read and erase: you, places, recipes and the diary (the last orders). It only keeps
what you say, never what a page or a file says, and nothing that looks like a password or a card number.

## What is never done alone

Decided in PadLab from the tool that the agent calls, not by Claude:

- Sending, publishing, paying and deleting ask every time, even in a skill that acts. What a service's tool
  does is known by its name, and a command by a list of known words. A click on a page counts as using the
  browser: there it is Claude who has been told to ask before it sends or buys.
- The apps and pages of **«Never look at»** are not opened nor read.
- A skill that is off is not used, and one that the agent was not given asks.

What you allowed in Claude Code does not count here, where nobody is watching: the agent asks. What you denied
there stays denied.

## Where it is

`brain.json`, next to PadLab's settings, only for your user. The agents work in the `brain` folder beside it,
and leave what they make in `Documents/PadLab` unless you say where. Their conversations are kept by Claude
Code, as any other.

## Checking it

`padlab --demo --tab=brain` (`--brain=skills`, `teach`, `memory`, `settings`), `padlab --panel=brain`
(`brain-voice`, `brain-agent`, `brain-done`, `brain-move`) and `padlab --order=agent-asks` (`agent-news`) show samples.
`cargo test -- --ignored an_agent_for_real --nocapture` sends one with your account.
