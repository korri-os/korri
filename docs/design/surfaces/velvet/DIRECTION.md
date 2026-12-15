# Velvet

A cinema before the film: a dark house, lit by the game in front of you.
Built: `clients/shell/packages/velvet/` (#423, #424, #425). The mockup that
led to it holds real box art and so lives outside the repository
(`~/code/sandbox/korri-mockups/theater`, `DECISIONS.md` there); nothing in the
package or its previews comes from it. The package's own README has the
structure, the plan, the limits and the list of screens.

**Skeleton.** Depth, not pages. Home is one game filling the stage. Down is
the row under it, then the lobby's shelves, then a set of games; Confirm on
any game opens it over the whole stage, and Confirm again starts it. Back
goes up one level, always.

**Memorable element.** The stage light. The house is near black, and what
lights it is the focused game: its hero as a band across the top, its colour
as a glow where there is no hero, a colour from its title where there is no
art at all. Move the focus and the house changes colour.

**Palette.**

| Name | Value | Use |
| --- | --- | --- |
| House down | `#040406` | The stage, every ground |
| House light | `#f3eee6` | Titles, the focus edge, the one filled button |
| Usher | `#b3ada3` | Facts and quiet words |
| Ink | `#0a0a0c` | Words on House light |
| Exit | `#f0655a` | What cannot be undone, what went wrong, a battery at 15 % and under (ADR 0094); never decoration |
| Velvet | House down with alpha | Scrims and veils |
| The light | from the art's `color`, else one of twelve gels by title | Saturation 0.30 to 0.62; as bright as lets House light keep 4.5 to 1 on its core |

No blue accent: the only saturated token is Exit.

**Type.** Big Shoulders ExtraBold, caps, for display (titles, heads, the
no-art card). Archivo, semi-condensed, 400 and 700, for everything read as a
sentence or a fact. Both SIL OFL 1.1; the licence texts are in the package's
`fonts/`.

**Text.** A logo instead of a title where Korri has one. Facts (system, last
played, time played, where it plays) only after the focus rests 450 ms. No
description, no genre, no year: Korri publishes none.

**Text entry (C29).** A keyboard over the lower part of the stage: five rows
of ten, letters, a symbols layer, Space, Delete, Done; the draft and what it
is for stand over it. A secret shows as dots and has "Clear key". The stage
goes dark under it; Back puts it away.

## Motion

| What | How | Token |
| --- | --- | --- |
| Velvet opens | The house lights come up from dark, once | `t-open` 700 ms |
| Focus moves | The tile grows 1.08 from its foot and takes the edge; neighbours never shift | `t-focus` 240 ms, `cubic-bezier(0.16, 1, 0.3, 1)`, no overshoot |
| The stage changes game | The band and the light cross-fade, no dark dip | `t-backdrop` 380 ms, `t-light` 420 ms |
| A level down or up | The page slides a window's height | `t-layer` 420 ms, `t-level` 360 ms |
| A shelf or a row of a set comes into focus | The lobby and the set move one whole step | `t-focus` 240 ms, `t-scroll` 260 ms |
| A tile arrives | Opacity 0 to 1 and scale 0.95 to 1 | `t-reveal` 420 ms, `t-stagger` 40 ms |
| A row not in focus | Under a veil at about half | `t-focus` |
| Facts | After the focus rests | `dwell` 450 ms, then `t-meta` 300 ms |
| The detail | On the stage inside | `t-detail` 150 ms |
| A sheet | From the right edge | `t-sheet` 220 ms |
| Rest | After 2 s the hero drifts, 18 s each way, 10 % at most; any press stops it at once | `drift` |
| Reduced motion | Every change lands at once; no drift | `velvet.motion`, mark `device` |

No live blur anywhere (the authoring gate).

## Capability map

```
C1  Loading: the house lights and nothing else, the Menu pill in focus. Error: THE LIBRARY DID NOT OPEN, Try again. Empty: THE STAGE IS YOURS, Find games focused, Open settings beside it. Ready: the pick.
C2  The pick, the row, the lobby's shelves, a set. A section that is not Korri's own is a shelf, "Plays on <section>". Art of any shape: hero as the stage, logo as the name, poster as the tile, a square cover over a field, else the no-art card (a system poster, or a pattern tile).
C3  Facts under the name after the dwell: Ready to resume, when it was last played, time played. The Not started shelf holds games never played.
    In the row under the pick the name stands once (owner, 2026-11-20): the facts over the row, the name on the focused tile's own drawing, or on a line under a poster.
C33 The detail's note: "Needs a 1.2 GB download before it can start", then its progress, or that it waits behind another.
C4  The detail. One place: Play (Resume). Two or more: one button a place, "Play on <place>"; none is chosen for the person.
    On the game page (not home's Stage) a game with no wide picture stands its card at the left, beside the title and Play (owner, 2026-12-15): its poster, square cover or no-art card, 0.6 of the Stage high; it gives way on a narrow or small window.
C5  The detail's More, and `options`: a sheet of the game's actions; a destructive one asks first.
C6  No answer yet: text search is out of scope for the first cut. Sort (recent, A to Z, most played) and the system filter stand in.
C7  The curtain: the house goes dark, the kicker in caps, the game's name over it, Cancel when Korri offers it. A failure the work goes on past is Velvet's own sentence under the name, before Korri's detail (src/words/en.ts).
C8  The curtain, "Playing now", no button.
C9  The curtain: the game's mark, then the Exit mark over what was tried ("Couldn't start"), then why in one sentence of Velvet's own (src/words/en.ts; a code it does not know says "Something went wrong. Try again."), Dismiss, and Try again when Korri can. No code or message of Korri's reaches the stage.
C10 The error page's Try again; the house menu's device actions.
C31 The curtain as a question: Korri's words, its two answers, the safe one focused.
C32 A bar under the kicker with Korri's words about it; launch steps as a row of bars, with one line under them: Korri's detail, else the step's name (owner, 2026-11-20: a launch says each thing once; a kicker that only says the title is starting is not repeated under the title).
C42 A notice at the stage's foot when an invite arrives; Invites in the house menu, each with its answers.
C43 The curtain: the session is paused elsewhere, with Korri's actions.
C44 The curtain: the game's mark, the Exit mark over "Session ended", why in Velvet's words ("Lost zao.", "The game ended on zao."), and Dismiss.
C45 A fact in the overlay, under the clock: who is playing, by name.
C34 A fact in the detail: Saves in sync, Saves not in sync, Saves kept by Steam, Two saves to choose from.
C35 The detail's Choose a save, and the curtain: each save a button with its device and how long ago it was made ("3 h 20 min ago"; a date past thirty days). Never a clock time: Korri's times are UTC and a surface has no zone.
C47 The curtain as a question before a launch: the game's mark, "In use on zao" (a device Korri has no label for is "another device") or "Save may not load", then since when it has been open and each warning, in Velvet's words. Korri's Launch anyway and Cancel; Cancel is focused, and Back runs it.
C36 Saves, a list page: each save a row named by how long ago it was made, restore asks first.
C11 Run with, a list page: one row a runner, the one in force marked.
C37 Launch settings, a list page: where the game runs under the title; one list, rows by group, each setting once; a changed row says what it was beside its value; a row that cannot change rests and says why; while a row is changed the last row is where the changes are kept; Reload and Close at its foot, and first under Korri's message.
C38 Profiles are rows of Korri's Profile group; a profile is also a place the keep row offers. Back runs Korri's close action.
C12 Settings, a list page: a quiet head a group, a row an item, its value at the right.
C13 Choice: Left and Right step through the choices and send at once; Confirm steps forward. Range: a track. Text, number and secret: the keyboard. Action: Confirm; a destructive one asks on the curtain.
C14 The row says Saving; a problem stands under its row in Exit.
C15 The house menu's lower rows: Allow controllers, Restart Korri, Sleep, Power off (in Exit).
C16 Identity and backup: Back up this identity, the password on the keyboard, then the QR code and the text beside the rows.
C17 Switch to a backup: the text, then the password, then what to do with the old identity.
C18 Switch to a bunker: its address on the keyboard.
C19 Retired identities as rows; one opens the curtain: Cancel, Back it up, Delete.
C20 The curtain: working, done, or what went wrong.
C21 The Wi-Fi page's subtitle; the house menu's Wi-Fi row names the network.
C22 Wi-Fi, a list page: Scan, then a row a network with its bars, Saved, Open or Needs a password.
C23 Confirm on a network; its password on the keyboard; a wrong one opens the keyboard again; Hidden network asks for a name.
C24 A panel on the left of the running game: PAUSED or the game's name, the cluster (C46) at the right of its line, Continue first, Korri's controls by group, Exit in Exit. The battery is the cluster's; the panel's readouts are the stream's.
C25 A list page a step, "Step 2 of 4": controllers, Wi-Fi, names, the starter pack when offered, then Finish.
C39 Find games, a list page: a row a provider.
C40 A provider's page: Search opens the keyboard; results as rows.
C41 An entry's page: its words, Get, then what the download needs, its bar, Cancel.
C26 The cluster (C46) beside the Menu pill on home and the empty library; the build at the foot of Settings.
C46 The cluster, top right of every screen at one height (home, the pause panel, every list page, the detail, a set): the clock, the network, the battery, then Menu where the screen has one. Quiet: House light in the small type. Network: Wi-Fi as 0 to 4 bars (the Wi-Fi page's), the plain Wi-Fi mark when Korri gives no strength, a wired mark, a struck-out Wi-Fi mark offline, nothing without a network. Battery: a cell filled to its level and "82%"; a bolt while it charges, alone when Korri gives no percent; nothing without a battery or a percent. At 15 % and under, not charging, cell and percent in Exit (ADR 0094). A short room gives up the percent, then the clock; the glyphs stay. A set's "now" readout gives way to it.
C27 After 2 s of rest the stage drifts. There is no attract screen.
C28 `confirm` opens and starts; `back` goes up; `menu` opens the house menu; `options` opens sort and filter in a set and a game's actions in the detail; `system` opens Settings.
C29 The keyboard (above).
C30 One focus, always in sight: a white edge and a tile grown from its foot; a filled pill; a filled row. Hidden while a finger is in use.
```
