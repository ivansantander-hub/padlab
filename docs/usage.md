# Usage tab

[← README](../README.md)

The **Usage** tab shows how much of the day goes through the keyboard, the trackpad, the mouse, the pad and
Claude's voice (today, week or month), and whether the pad is taking over. Only physical input
counts: a listen-only event tap (Input Monitoring) drops every event PadLab posts itself, so
what the pad types never shows up as keyboard; without the permission it falls back to macOS's
time since the last key or mouse event while the pad is quiet. Trackpad and mouse are told
apart by what is plugged in (and, with both, by trackpad touches). Time is active time: the
pause after an input belongs to its device for at most 10 seconds, so a brief touch while
reading or in a call counts for seconds, not minutes; pointer twitches under 3 px are ignored.
Voice is the time Claude's voice is on (Y, or dictating with X) plus macOS Dictation when X starts it, which counts
while macOS itself is recording: a call or another app with the microphone open does not count (only
who records is read, never the sound). Voice stops counting after five minutes without touching
anything, and nothing counts while the screen is locked. It shows the split, **hand switches per hour** between keyboard and
pointer (each costs ~0.4 s, KLM homing) against a baseline set by the first 7 days with real use,
the time the pad saved (Keystroke-Level Model estimate), the pad's share this week against the
last, a 30-day trend with its 7-day average, the apps with the most use (flagging those still
driven mostly by the pointer) and the pad actions used most. Time with PadLab's own window in front
is not counted (that is testing, not daily use). Only counts and seconds per day and
app are kept, never which key, in `~/Library/Application Support/PadLab/activity.json`. The
menu bar shows today's line («Hoy: 17 % con control · 38 cambios de mano/h»).
