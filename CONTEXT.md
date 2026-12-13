# Korri

Product terms shared across Korri devices. These definitions distinguish the product promise from work still being tested.

## Language

**Supported image**:
A Korri installation image verified to meet all agreed product requirements that apply to its device. It can have explicit limitations in hardware features that the product does not require.

**Development image**:
A Korri installation image that has not qualified as a supported image. It can boot and provide some features without meeting all applicable product requirements.

**Required plugin**:
A plugin needed for a Korri release to provide an agreed required behavior on a device. Inclusion in a default bundle alone does not make it required.

**Publisher**:
The author identity behind one plugin namespace, such as `@korri`. A device owner trusts a publisher on one device. Plugins run with full trust; nobody approves them (ADR 0117).
_Avoid_: vendor, developer account

**Plugin repository**:
The set of plugin releases that one publisher hosts at one web address. A device owner adds it by its address. Korri hosts only its own.
_Avoid_: store, marketplace, plugin source

**Unsigned plugin**:
A plugin with no publisher signature. Its namespace proves nothing about who made it.

**Sideload**:
Putting an author's own plugin build on a device without a plugin repository.

**Person key**:
The key that identifies one person to Korri, made from that person's recovery words. It is used only for Korri, never as the person's social Nostr identity. korrid never stores its private half; it carries the recovery words in memory only while the person uses them.
_Avoid_: account, user key, login, npub

**Recovery words**:
The 12 words, with a QR code of them, from which a person key is made. After setup they are the only copy of the person key, kept on paper. The person needs them to undo a removal or an admission, to move a device off its automatic identity, when every owned device is lost, or, for a family member made on another person's device, to set up their first own device.
_Avoid_: seed, backup phrase, mnemonic

**Person name**:
The name Korri shows for a person key: the name the person typed during setup. When there is none, Korri shows the device's label in place of a person.
_Avoid_: username, display name, nickname

**Device owner**:
The person key that one device key is bound to, by an owner statement or a vouch. It is the person for every local call on that device.
_Avoid_: active user, current user

**Local signer**:
A separate service on a device that holds a person key and signs for korrid on request.
_Avoid_: keystore, wallet

**Automatic identity**:
The person key a device makes when setup ends without a join. It is a real person key, not a temporary account. The device shows its recovery words, then erases the key.
_Avoid_: guest account, default user

**Join**:
Binding a device that has no owner to an existing person key: an owned device vouches for it after the person enters the join confirmation code and accepts it on the owned device. The device receives no copy of the person key.
_Avoid_: pair, link, sign in, adopt

**Removal**:
Ending one device's membership in a person's devices. Any owned device can remove another, and the person key can undo it.
_Avoid_: unpair, forget, sign out

**Vouch**:
An owned device's signed approval of a join. It makes the new device owned, as an owner statement does.
_Avoid_: delegation, invite

**Join confirmation code**:
The 10-symbol code an owned device shows during a join: a public nameplate, then a secret. The person enters it on the new device, with controller buttons or as digits, and it works once.
_Avoid_: PIN, pairing code, password, join code

**Identity switch**:
The explicit, consented replacement of a device owner by a different person key. It is the only way device authority moves.
_Avoid_: login, account transfer, sign in

**Family member**:
A person with their own person key and a lasting place among another person's devices, until they are removed or leave. A device owner, their family members and guests are the three tiers of people on a device.
_Avoid_: household, member, resident, admin, normal user, family (alone, for one person)

**Guest**:
A person who uses another person's devices for one visit and keeps nothing after it. A guest needs no person key. When they have one, it gives them no lasting place.
_Avoid_: anonymous user, visitor, guest account

**Lead**:
The person whose save history, profiles and launch settings a session uses: the person a device plays as when the game starts. When people play together on one device, all progress goes to the lead.
_Avoid_: player, active user, current user, profile

**Visit**:
The time a guest spends at a device or on its stream. Anyone at a device can start one. It ends when someone picks another person on the device, when the device shuts down, or, on a stream, when the session ends or the guest disconnects. A guest's saves last until the visit ends.
_Avoid_: guest session, stay

**Client part**:
The part of a device's software that people see and touch on that device: the shell, its screen and its local controls. A device without people at it has no client part.
_Avoid_: client device, frontend, UI mode

**Server part**:
The part of a device's software that runs content for any peer: korrid, plugins, games and their stream. It names software on a device, never a device role.
_Avoid_: server device, host, headless device, upstream

**Live session**:
The one exact game launch a device holds as active. Every session control names it and is refused for any other launch. Its launch modifiers belong to it: they freeze, resume and end with the game.
_Avoid_: current game, running process

**Controller seat**:
A stable Korri input position to which a controller is bound. A seat is distinct from a physical controller and from a player inside a game. People see it as **seat**. On the device that holds a live session, controllers take seats in the order they first press a button: the first to press is seat 1, whether the controller is on that device or on a device playing its stream.
_Avoid_: physical controller, game player

**Pending launch**:
A launch Korri accepted to start that is not yet a live session. A device can hold several, and each one is named by its exact launch.
_Avoid_: queued game, loading game

**Cancel**:
Stopping a launch before its game takes the screen. A pending launch never starts, and a live session that has not taken the screen yet is ended.
_Avoid_: abort, kill, quit

**Takes the screen**:
A game takes the screen at its first frame: the first picture that the compositor it draws to accepts from any window of that launch, such as a launcher before the game itself. It happens once per launch. This is the same moment on the device's own display and on every stream of the game. Until then, Korri shows its own starting screen, where the launch can still be cancelled. The game's sound is muted and its controller presses are dropped; neither is replayed later. A first frame can be black: Korri reports that the game drew, not what it drew.
_Avoid_: game started, window shown, handoff

**Launch modifier**:
A plugin that changes how another plugin's game launch runs, without being the game's runner. Gamescope is one.
_Avoid_: wrapper, launch companion

**Steam engine**:
Valve's library that signs in to Steam, installs games and answers a running game's Steam requests, with no Steam client or Steam UI.
_Avoid_: headless Steam, Steam backend

**Steam client**:
Valve's full Steam program, with its window, store and web UI, which also contains the Steam engine.
_Avoid_: Steam, Steam app

**Seat reservation**:
A controller's claim to its seat during a live session, including while it is disconnected or the person leaves the session.
_Avoid_: connected controller

**Leave**:
Moving away from a live session without ending it. The game keeps running and Korri holds all of its input until the user resumes it.
_Avoid_: pause, minimise, background

**Resume**:
Coming back to a live session. Korri raises its window and gives it live input again.
_Avoid_: return, unpause

**End**:
Destroying a live session on purpose. Unsaved progress is lost. When Korri cannot stop the game's app, End closes the live session and the app may keep running.
_Avoid_: quit, kill, close

**Gameplay overlay**:
The screen Korri shows over a live session while the game keeps running. It offers resume, end, disconnect, the full Korri screen, the actions the active plugin supports, and the stream controls of the viewer. A pause exists only as an action of the plugin.
_Avoid_: pause menu, system panel

**Disconnect**:
Stopping a stream while the game keeps running on the device that runs it. The live session continues and can be played again.
_Avoid_: quit, stop, detach

**Status strip**:
A line of facts shown with the gameplay overlay: the time, the battery, the stream's health and the game's name. It takes no input.
_Avoid_: HUD, status bar

**Stream control**:
A control over how a device shows and drives a stream, such as screen fit or mouse mode. Each viewer declares the stream controls it supports.
_Avoid_: Moonlight setting, viewer option

**Viewer**:
The software on a device that shows a stream from another device and sends the person's input back to it. It belongs to the device's client part.
_Avoid_: stream viewer, stream client, Moonlight

**Shared play**:
More than one device playing one game together. Stream play and netplay are its two kinds.
_Avoid_: co-op, multiplayer, join

**Stream play**:
Shared play in which one device runs the game and holds the live session, and other devices play on its stream. Their controllers take controller seats in that session in first-press order, as the holder's own controllers do. They can play and watch, but only the device that holds the session, or the device that started the game on it, can end it or change it. After that device disconnects, any device of the federation that can stream the game may end it or change it.
_Avoid_: remote play, guest stream, player two

**Streamed game**:
A game that another device runs while this device plays it on that device's stream. The device that runs the game applies the launch settings.
_Avoid_: far game, remote game, peer game

**Netplay**:
Shared play in which each device runs its own copy of the game, and the copies are kept in step. As in stream play, the device that holds the live session controls it: it hosts netplay, and only it can end it or change it. Only the holder's saves go into the save history.
_Avoid_: online play, linked play

**Signal**:
A message between devices that is lost when no device is listening. A device that missed one catches up by asking. An invite is a signal.
_Avoid_: notification, event, ephemeral message

**Record**:
Data that devices keep until every device of the federation has it, even after the device that made it goes offline. Devices that are online together copy it to each other. Settings, the person name and saves are records.
_Avoid_: durable message, sync item, state

**Nearby link**:
A private Wi-Fi network that one device starts so that a device next to it can reach it with no router and no internet.
_Avoid_: hotspot, local link, direct link, ad hoc network

**Private network**:
A network laid over the internet that gives each of a person's devices an address its other devices can reach from anywhere, such as Tailscale or ZeroTier. A plugin brings it; Korri sees only its addresses.
_Avoid_: overlay, overlay network, VPN, tailnet, mesh

**Account sign-in**:
A plugin's link between a device and the person's account at an outside service, made by approving that service's own QR code on a phone. Each service has its own.
_Avoid_: login, pairing, Steam sign-in (for the general case)

**Invite**:
What an idle device shows when another device holds a live session that it can take part in through shared play. It names the person who is playing and the game, not the kind of shared play; the receiving device chooses its route. It lasts until the session ends, the device is no longer idle, or the person dismisses it.
_Avoid_: notification, broadcast, request

**Product module**:
The one shared composition of every required Korri part. Every device installs it whole.
_Avoid_: base, shared config, host module

**Hardware fact**:
A value only a device can supply, such as its display, kernel, or input map. It changes how the product runs, never what the product contains.
_Avoid_: device override, device setting

**Recorded limit**:
An explicit statement that an optional hardware feature is absent or unverified on one device. It is the only allowed omission from the product.
_Avoid_: disabled feature, workaround

**Product check**:
The single evaluation-time check that every device configuration contains every required part. Passing it allows a build, not a support claim.
_Avoid_: module check, lint

**Delivery**:
A published installation image and its complete signed-cache closure from the same commit. A supported image needs both.
_Avoid_: release, artifact

**Sleep**:
What a device does when the person closes the lid, presses the power key, asks for it, or leaves the device idle: deep sleep first, then hibernation after a time, like a laptop. On wake the person sees exactly what was on screen, the game included. A device with no sleep state powers off instead.
_Avoid_: suspend, standby, light sleep

**Sleep state**:
One kind of device sleep a device model can provide: deep sleep or hibernation. A device declares every state it has, and declares none when it has no sleep.
_Avoid_: sleep tier, suspend support, power mode

**Deep sleep**:
Suspend to RAM. The live session is frozen in memory and is back within moments of waking.
_Avoid_: S3, mem, real suspend

**Hibernation**:
The device writes its memory to storage and powers off. On wake the live session is back as it was, after a slower start.
_Avoid_: suspend to disk, S4

### Displays

**Display**:
A physical output that shows pictures, such as a built-in panel, a connected TV or a monitor. Every display belongs to exactly one device, and a device can have any number of them.
_Avoid_: screen, panel, output, monitor

**Display arrangement**:
Where a device's displays sit relative to each other, such as one above the other or side by side. Built-in displays have a fixed arrangement that the device declares; a person arranges the displays they connect.
_Avoid_: layout, display setup, topology

**Main display**:
The display that shows content with a single pane, the portal and Korri's own notices when nothing says otherwise. A device declares it; a device with one display has it as its main display.
_Avoid_: primary screen, default output

**Companion display**:
The display that is a session's companion screen: overlay-type panes, such as the gameplay overlay, fill it whatever shows there. It is a role, not a position. Today only a device's own display can hold it, and only when the device declares it (the AYN Thor's bottom panel). A session without one shows the gameplay overlay over the game on the main display (ADR 0109).
_Avoid_: second screen, secondary display, bottom screen, free display

**Shape owner**:
The connected device whose screen determines a streamed session's display shape.
The first connected viewer owns the shape. When it leaves, the longest-connected
remaining viewer takes ownership. Other viewers do not change the shared shape.
_Avoid_: primary client, master viewer

**Unwatched display**:
A display that no person looks at, such as a dummy plug that exists only so a device's picture can be streamed. Being unwatched is a hardware fact of the device. Korri never powers an unwatched display off for idleness.
_Avoid_: headless display, dummy display, virtual screen

**Pane**:
One image that a game or surface produces, such as the upper or lower picture of a Nintendo DS game. A game has one pane unless its system has more; each pane is shown on one display.
_Avoid_: view, screen, picture, feed

**Web screen**:
A surface shown in a browser on another machine, served by the device it belongs to. It is a screen of that device like any other and can show any surface.
_Avoid_: portal, web UI, web app, dashboard, admin page

**Management surface**:
The surface that covers every capability plainly, so a person is never stuck in a surface that lacks one. A web screen shows it first. It has no name of its own yet.
_Avoid_: Bonfire, management app, settings app, admin panel, default surface, fallback surface

**Drawer**:
The management surface as it comes in from a screen edge beside another surface. Part open, it is a narrow column for one thing; fully open, it fills the display. The surface behind cannot be used while it is open.
_Avoid_: guide, quick menu, overlay, modal, picture in picture, sheet

### Content and discovery

**Library item**:
One thing in the library that a person plays, watches or listens to, with every release of it on every device. Each library item has one item kind.
_Avoid_: content, media, title, entry

**Item kind**:
What sort of library item something is: game, movie, episode, track or audiobook. Korri defines the item kinds itself; plugins provide items of those kinds and cannot add a kind.
_Avoid_: media type, content type, category

**Movie**:
A library item that is one feature-length video, not part of a show (owner, 2026-12-12).
_Avoid_: film, video

**Show**:
A named set of episodes of video, in seasons. A person sees shows as "TV shows" (owner, 2026-12-12).
_Avoid_: series

**Season**:
A numbered set of one show's episodes.
_Avoid_: series (for one season), volume

**Podcast**:
A named set of episodes that one feed publishes.
_Avoid_: feed, channel, show

**Episode**:
A library item that is one installment of a show or of a podcast.
_Avoid_: podcast (for one episode), show

**Track**:
A library item that is one piece of recorded music.
_Avoid_: song

**Album**:
A named, ordered set of tracks that was released together.
_Avoid_: record, release (for an album)

**Artist**:
The person or group credited with a track or an album.
_Avoid_: band, performer

**Audiobook**:
A library item that is one book read aloud.
_Avoid_: book (alone), narration

**Listening**:
The one session per device that plays tracks, episodes and audiobooks: what plays, what comes next, and where it is in the item. korrid holds it; surfaces and the gameplay overlay show it and send requests to it; plugins only provide the items. A person sees it as "Music" where they browse it, and its volume as the media level.
_Avoid_: music channel, channel, now playing (for the session), player

**Watching**:
The one session per device that plays movies and episodes of shows on the device's main display: what plays and where it is in the item. korrid holds it; surfaces show it and send requests to it; plugins only provide the items. Starting it pauses listening. A game and watching never hold the screen together (ADR 0123).
_Avoid_: viewing, video channel, now playing (for the session), player

**Player**:
A program, declared by a plugin, that plays the releases that listening or watching hands it: for listening, the one that plays and the one after it. A player says whether it draws video. korrid starts it, drives it through one protocol and sets its volume. It is not a runner: it has no launch settings, profiles or saves.
_Avoid_: runner (for audio), audio backend, output

**Media level** and **Game level**:
The two volumes a person sets while a game runs: the listening's and the game's. Listening keeps playing at the media level when a game starts. "Media" covers everything listening plays: music, podcasts and later audiobooks (owner, 2026-12-09), and what watching plays (ADR 0123).
_Avoid_: music level, channel volume, mix, ducking

**System**:
A kind of game, declared by plugins, with rules for what one game of that kind looks like. Korri knows no system of its own.
_Avoid_: platform, console, core

**System group**:
A named set of related systems that one library folder can hold together, such as Game Boy and Game Boy Color. Only plugins declare system groups.
_Avoid_: family, platform, collection

**Library folder**:
A folder on one device that discovery scans, paired with exactly one system or one system group.
_Avoid_: source, game folder, entry point, ROM folder

**Layout**:
A pattern that says where one game sits inside a library folder and which values its path names.
_Avoid_: shape, glob, folder structure

**Title cleaning**:
Turning the raw title that a layout captures into the clean title that the library keeps for a game. A system plugin may clean a title with its own data; Korri's generic cleaning applies only when no plugin answers. The raw name stays with the release's location.
_Avoid_: title rewrite, normalization, fallback title

**Game**:
A library item that a person plays, with every release of it on every device. It is the only item kind that has a system.
_Avoid_: title, entry, ROM

**Release**:
One version of a library item's content. A remote release, such as one version of a film on a media server, is identified by its provider's reference and has no bytes on any device until it is installed. Each release of a film, episode, track or audiobook states what it needs to play: video or audio only, and its formats. A device chooses among the releases it can play. A file release is identified by its content bytes, so new bytes make a new release; a multi-disc game's discs form one release. A folder release is identified by its library folder and path on one device, and stays one release until a person says otherwise. A replaced release stays in the game's history as unavailable.
_Avoid_: ROM, build, file

**Public id**:
The id that an outside authority, such as Wikidata or IGDB, gives a system or a game. One authority can give one thing several ids, because it can split what Korri treats as one (IGDB has separate SNES and Super Famicom platforms); a match on any of them counts. A game's public id for an art source comes from its first accepted match. It is not a link.
_Avoid_: external id, canonical id

**Game identity**:
What makes copies on different devices the same game: a provider reference, a hash list some plugin may contribute, or a link.
_Avoid_: game ID, fold key

**Link**:
A statement, signed by one person, that two games are the same game. It holds for every person and device in the federation; only its author can undo it.
_Avoid_: merge, match, personal link

**Declared game**:
A game a plugin states directly, naming its releases' hashes and any files it prepared or artifacts that hold them, instead of one discovery found in a library folder. A hash list is a set of declared games. A declared game whose release comes from artifacts is in the library before its artifacts are on the device.
_Avoid_: prepared game, plugin game, hash database

**Starter pack**:
A one-time offer that adds a set of games and the runners that play them, during setup or later. Its games are acquired from providers like any download, and work offline when the device already holds their content. After it runs, each game and each plugin stands alone: its games belong to the device's library as if the person had added them, the person can remove any game or runner, and the starter pack keeps no claim on what it added. Removing a game or a runner never removes saves. A removed game stays in library history as unavailable. The person can run a starter pack again; it adds back only what is missing, after asking.
_Avoid_: bundle, game pack, pack plugin

**Artifact**:
A download a plugin declares by fixed address and hash. Korri fetches it, checks it and unpacks it on the device that needs it, and can fetch it again if it is lost. It can hold a runtime or a game's content.
_Avoid_: payload, package, download (alone), delivery

**Install**:
Putting a release of a library item on a device so that it plays there. Downloading a film or an episode for offline play is an install. Every way a release arrives is an install: from a provider, from an artifact, or from devices of the federation that hold the same release, in pieces from all of them at once. An installed release stays in the device's library until the person removes it.
_Avoid_: copy, copied release, transfer, sideload, sync, download (alone)

**Install source**:
A place that one install can take pieces from: a device that holds the same release, a provider or an artifact address. For a folder release, only devices whose files match are sources of one install.
_Avoid_: seed, peer, mirror

**Variant**:
A game that is a port, edition or standalone mod of another game.
_Avoid_: fork, remake

**Add-on**:
Content with its own identity that is applied to a release of another game when it starts, such as a mod, a patch or a texture pack. A plugin declares it or a person adds it, and a person ties it to its base game; discovery never finds one.
_Avoid_: DLC, extension, mod (alone)

**Launch settings**:
The values that shape how a game runs, such as its runner, the runner's settings, CPU limits and hooks. Any value can be set on the device, a system, a game or one launch, and each of these can limit it to one runner. For each value, the most specific place that sets it wins. They hold for one session and end with it.
_Avoid_: config, policy, cascade

**One-launch value**:
A launch setting that a person sets for one launch only. It ends with that session unless the person keeps it, which moves it to the game, or on request to the device, a system, a release or a profile. Hooks, environment variables and arguments cannot be one-launch values. For a streamed game, the one-launch values go with the launch to the device that runs the game, and only a device of that device's owner can send them.
_Avoid_: ephemeral setting, temporary override, session setting

**Runner scope**:
Which runners a launch setting applies to: any runner or one runner.
_Avoid_: runner layer, runner override

**Setting section**:
A named group of settings, such as `video` or `input`. Every section outside the runner-only bucket is shared and means the same thing for every plugin.
_Avoid_: category, group, namespace

**Shared setting**:
A setting whose path, shape and meaning Korri defines once for every runner. It can be set for any runner. The chosen runner, an engine adapter or the game's settings map translates it into the program's own settings; otherwise it is skipped with a warning.
_Avoid_: general preference, common setting, global setting

**Runner-only setting**:
A setting that only one runner has. It lives in the `plugin` bucket, which every runner, modifier and launch service uses for this, is never translated, and applies only where a place limits it to that runner.
_Avoid_: native setting, custom setting, extra setting

**Game-only setting**:
One of a game's own settings that has no shared name, such as ICO's subtitles, added in that game's library entry and shown only for that game. It can later become a shared setting.
_Avoid_: custom setting, native setting, extra setting

**Setting path**:
The dotted name of one setting value inside its sections, such as `video.fps`. The most specific place that sets a path wins for that path alone.
_Avoid_: key (alone), option, flag

**Cleared setting**:
A setting path that a place sets to nothing, so values from less specific places no longer apply and the plugin's own default holds, as if no place had set it.
_Avoid_: reset, unset, tombstone

**Settings map**:
The record, in one game's library entry, of where the game takes each of its settings (a key in one of its files, an environment variable or a command-line argument) and how Korri's value is converted for it.
_Avoid_: mapping, binding, setting translation

**Engine adapter**:
A launch modifier that translates shared settings into the settings store that one game engine gives every game built on it, such as Unreal's `GameUserSettings.ini`.
_Avoid_: engine plugin, engine profile

**Diff watching**:
Comparing a game's config locations before and after a session to find which keys a person changed in the game's own menu.
_Avoid_: config sniffing, learn mode

**Launch service**:
A program that runs beside the game on the same device, such as the streaming host, whose settings are launch settings and take effect before the game starts.
_Avoid_: daemon, companion, sidecar

**Hook**:
A command that runs on the device just before a game starts or just after its session ends, as the game's user and inside the game's sandbox.
_Avoid_: script, trigger, callback

**Routine**:
A named list of hooks that any place in the launch settings can use.
_Avoid_: hook set, hook profile, preset

**Attention list**:
The files on one device that discovery could not identify or could not decide between, shown to everyone on that device to resolve.
_Avoid_: errors, unmatched, inbox

### Art

**Art source**:
One place a device gets a game's art from: an art plugin's site, a peer that holds the game, or the surface's own drawing when no other source has art. A person brings their own credentials to a site; Korri ships no key.
_Avoid_: provider, artwork provider, art plugin (for a peer or a drawing)

**Art layer**:
The place of one art source in the order a device tries them: the device's own art plugins, then a peer, then the surface's own drawing. The art plugins share one layer: the device keeps the candidates of every one, and the surface picks by measured shape and resolution. No source and no person sets a layer or a priority.
_Avoid_: priority, tier, fallback chain

**Match**:
The one game in an art source that a game's clean title names exactly, once accents, case and punctuation are ignored. A match is never a guess: when two of the source's games fit and the system or release year does not separate them, there is no match. It is not a link.
_Avoid_: fuzzy match, best match, link

### Saves

**Save history**:
The record of everything one person's play has saved for one game, on every device and every release. It is a chain of save snapshots, and it can hold splits.
_Avoid_: cloud save, save folder, save slot

**Save snapshot**:
One game's complete saves for one person, captured as one unit after a game exits. It names the snapshot its session started from and the release it ran. It holds in-game saves, savestates and screenshots.
_Avoid_: backup, version, save file

**Save location**:
A place on disk where one launch of a game writes that game's saves. The runner plugin declares it; korrid reads and writes it.
_Avoid_: save path, save dir, save folder

**Interrupted snapshot**:
A save snapshot made from what a game wrote before a crash or power loss, not after a clean exit. Korri keeps it and marks it.
_Avoid_: recovered save, partial save

**Split**:
Two save snapshots that started from the same snapshot and hold different saves or savestates. The person picks one to continue from; the other stays in the save history. Screenshots alone never make a split.
_Avoid_: conflict, divergence, fork

**In-use warning**:
A notice before launch that the same person's game is pending or live on another device, or has newer saves there that this device has not received. It never blocks a launch.
_Avoid_: lock, lease, checkout
