# audio-sink design

2026-12-12 · approved · builder check and Intent design-time review folded in

## Why

The owner's Bluetooth sources (today mainly a Fire TV Stick 4K, but any paired device that sends audio) play through the speakers of their Windows PC: the PC acts as an A2DP sink. Today that runs on ysc3839/AudioPlaybackConnector (v1), which has had no changes since 2020. With v1 the owner has to click the tray icon to connect, and sometimes the connection comes up with no sound. N0ahTM/AudioPlaybackConnector2 (v2) fixes those behaviours, but it's a ~36k-line C++26/WinUI 3/MSIX rewrite carrying Store and release machinery a one-person app doesn't need.

audio-sink is a private, owner-maintained rewrite: v2's behaviour, v1's size, and a fast custom UI. Success means the owner never has to open it for audio to work.

## Goals

- A paired device connects by itself (incoming connections), with no click on the PC.
- No silent connections: detect "streaming but no sound" and restart the audio path automatically.
- Recover from unexpected drops; quietly retry transient open failures.
- Starts with Windows and connects the last device at startup.
- A popup that opens instantly and does three jobs: switch device, disconnect completely, set a per-device volume.

## Non-goals

- Store/MSIX packaging, an installer, auto-update, code signing.
- Translations (English only), telemetry, a crash-report system, a CLI or named-pipe control.
- Device aliases, privacy redaction, Stream Deck, multiple simultaneous sources.
- macOS/Linux builds. The Bluetooth sink API (`Windows.Media.Audio.AudioPlaybackConnection`) is Windows-only.

## Anti-goals (failure even if it works)

- **Any sound or popup the owner didn't ask for.** It interrupts viewing and could blast audio. No Windows notifications at all, including on failure.
- A popup that is slow to appear.
- Growing into v2: a codebase the owner can't hold in their head.

## Constraints

- Windows 10 2004 (build 19041) or newer with an A2DP-capable Bluetooth adapter. The PC already advertises itself as a speaker (a registry Class-of-Device tweak, done outside this app).
- One portable `.exe`, unsigned, run per user.
- The owner works from a Mac. Day-to-day builds cross-compile there with `cargo-xwin`, and testing happens on the Windows PC with a real paired device.
- Licences: v1 and v2 are both MIT. Keep both copyright notices in `LICENSE`/credits.

## Approaches considered

| Approach | Trade-off | Verdict |
|---|---|---|
| A. Fork v1 (C++/WinRT) + Dear ImGui | Keeps v1's history, and v2's C++ fixes port nearly line for line. Builds only on Windows, so every change from the Mac takes a 5–10 min Actions round trip. ImGui has almost no screen-reader support. | Rejected |
| **B. Rust rewrite + egui** | Same speed; Microsoft's `windows` crate covers the Bluetooth and audio APIs; cross-compiles on the Mac in seconds; egui ships AccessKit. A new codebase, but the working core is only ~1,500 lines. | **Picked by the owner** |
| C. Tauri / WebView2 web UI | Flexible look, but ~100 MB RAM and a noticeable delay on first open. | Rejected: against "fast" |

## Behaviour (decided)

### Connections

- **Listening:** for every paired A2DP source (`AudioPlaybackConnection::GetDeviceSelector()` + `DeviceWatcher`) that isn't blocked, create an `AudioPlaybackConnection` and call `StartAsync()` (accept incoming), but only while nothing is playing.
- **One source at a time; the playing one keeps it** (owner's decision). While a device is connected, every other device's connection is closed, so they can't connect. When the playing device stops, is switched away from or is turned off, every unblocked device listens again.
- **Switching** (popup "Switch"): open the new device first, close the old one only once the new one is open, and show `◌ switching to <name>`. If the new one fails, the old one keeps playing.
- **Startup:** listen as above, then try `OpenAsync()` on the last connected device unless it's blocked. If it isn't reachable (e.g. the TV is off), keep listening, with no error state.
- **Turn off = disconnect and block.** The device is closed and stops accepting incoming connections until the owner turns it on again from audio-sink. The block persists across restarts. A blocked device is never opened at startup. While it's blocked, the device uses its own audio output.
- **Connect / Switch on a turned-off device** (owner's decision, 2026-12-12): unblocks it, then connects it, or switches to it if something is playing. There's no separate Turn on button.
- **The source goes away** (state goes `Closed` without the owner asking, e.g. the device turned off or asleep, or a radio glitch; the PC can't tell which). Owner's decision: if "Reconnect after a drop" is on, try `OpenAsync()` a few times over about a minute (e.g. 2 s, 5 s, 15 s, 30 s), then go quiet. No error state: every unblocked device just listens again, and the device reconnects by itself when it wakes. Never retry for minutes; that could wake a sleeping TV, and it would paint the tray red every night.
- **Transient open failures** (`UnknownFailure`, notably `0x8007001F`, v2 issue #14): retried within the same short schedule.
- **Sleep/resume:** close connections on suspend and restore the previous state on resume (`◌ resuming`).
- **Bluetooth off or no adapter:** show it, and offer to open Bluetooth settings. Start listening again by itself when the radio comes back.

### Silent-audio recovery

Port the rules of v2's `AudioStreamRecoveryPolicy` (`AudioPlaybackConnector2/include/core/AudioStreamRecoveryPolicy.hpp` and `src/core/WindowsAudioStreamPlatform.cpp`, v2 commit `80279a9`):

- Once a second, find the device's A2DP sink capture endpoint ("<name> A2DP SNK"), read its jack state (is the source streaming?) and its peak level (`IAudioMeterInformation`), and find the matching loopback session on the render side (`IAudioSessionManager2`).
- If the source says it's streaming and the peak stays below 0.00001 for 3 samples, and no audio has been heard yet in this streaming episode, restart: mute the session (`ISimpleAudioVolume::SetMute`), hold 1 s, unmute, settle 1.5 s. Up to 3 restarts, spaced 3 s then 10 s. Silence after audio has already been heard is content (a pause), not a fault.
- One restart also runs right after each connection while nothing is audible.
- "Restart audio" in the popup runs the same restart by hand.
- All of this is silent: the popup and tray icon show it, nothing else does.

### Per-device volume

- Each device keeps its own level (0–100), set from the popup, applied with `ISimpleAudioVolume::SetMasterVolume` on that device's sink session. It's independent of the Windows master volume.
- Saved per device and re-applied every time that device connects, because Windows may reset the session.

### Settings and persistence

- Settings: Start with Windows (HKCU `Run` key), Let devices connect on their own, Reconnect after a drop (hint: "Tries again for about a minute if the link drops."), Fix silent audio. All on by default.
- Stored per user as one small JSON file in `%APPDATA%\audio-sink\`: the settings, the last device, and per device the blocked flag and volume. An unreadable file is renamed aside and defaults are used.
- A plain rolling text log in the same folder (bounded size) for debugging on the PC.
- One instance only. A second launch tells the first to open its popup, then exits.

## UI (decided)

Look: the owner's "trend" 1-bit world (`~/Documents/dev/code/trend/DESIGN.md`), taken as a reference, not shared code:

- Black ground, white monospace, 1 px dotted horizontal rules, square corners, no shadows, no transitions.
- Two weights. Mute grey (#9a9a9a) for secondary text.
- Signal colours keep trend's meanings: amber `◌` (#ffb000) = in progress or waiting (silent and restarting, reconnecting); red `×` (#f5666e) = off or blocked. A paper-white inverse chip (#ededed on black) = PLAYING.
- **Signature: the band under the header is a scrolling loudness history** (owner's decision, 2026-12-12, replacing a decorative wave nobody could read). While the popup is open, loudness is measured about 20 times a second. Each 2 px column is one reading, the newest on the right, and the column's height is the loudness (linear peak) with an ordered 8×8 Bayer dither on its top edge. Silence is a dotted flat line along the bottom. The history starts empty each time the popup opens and fills in from the right; columns not measured yet stay black, so they never look like silence, and it is never drawn under text.

Mockups (approved): `mockups/dither-look-v2.html` (main popup, three states) and `mockups/settings.html`; layout wireframes in `mockups/popup-shape-v2.html`. Where the copy differs (`Disconnect`, `paired`, the reconnect hint), this document wins.

### Main popup (left-click the tray icon)

Opens next to the tray, about 340 px wide, and closes when it loses focus or on Esc. Layout chosen from four wireframes (now-playing card, plus #1's blocked-device row):

1. Header: `audio-sink`, gear button.
2. Dither sound-meter band.
3. The current device in large type (long names truncated with an ellipsis), then the status line.
4. Volume slider (dotted track, solid fill, square thumb) and number.
5. `Restart audio` and `Turn off` buttons. ("Turn off" rather than "Disconnect", because the block survives restarts. A turned-off device's row says `turned off`.)
6. "Switch to" rows: each other paired device, `turned off` (grey) if it's blocked and no status otherwise, and one action, `Switch`. The list scrolls when it's long.
7. With nothing playing: "Nothing playing" and every device as a row, each with `Connect`.

States and their copy (a status line and the button that fixes it; none of them may fall back to the PLAYING screen):

| State | Status line | Action |
|---|---|---|
| Streaming, audible | `PLAYING` chip | — |
| Streaming, quiet after audio was heard (a pause in the content) | `PLAYING` chip, `quiet` | — |
| Connected, source not streaming | `connected, idle` | — |
| Silence restart running | `◌ SILENT restarting (1/3)` | Restart button shows `Restarting…` |
| Silence fix ran out of tries | `× still silent after 3 restarts` | `Restart audio` |
| Switching | `◌ switching to <name>` | — |
| Short reconnect after a drop | `◌ reconnecting (try 2)` | — |
| Resuming from sleep | `◌ resuming` | — |
| Nothing playing | `Nothing playing` | device rows |
| The last device is turned off | `<name> is turned off.` (built from the device name) | `Connect` on its row |
| Bluetooth off or no adapter | `× Bluetooth is off` | `Open Bluetooth settings` |
| No paired sources | `No paired sources` | `Pair a device` |

### Settings (gear; replaces the popup content, back button returns)

The four switches with one-line hints; links: Pair a new device (opens `ms-settings:bluetooth`), Open log folder, Quit audio-sink; a credits/version line.

### Tray icon

A 1-bit icon whose state is readable at 16 px: idle, playing, in progress (amber), and a problem that needs the owner (red: silence fix ran out of tries, Bluetooth off). A source going away is not a problem; the icon just returns to idle. The tooltip carries the state in words, e.g. `audio-sink: Living Room TV, playing`. Right-click opens a short menu: Open, Settings, Quit.

### Accessibility

- egui's AccessKit integration on. Every control is labelled; status lines get word-only labels (no "dotted circle"/"multiplication sign"); the dither band is hidden from AccessKit because the status text carries its meaning; truncated names keep their full name in the label.
- The whole popup works from the keyboard: Tab order follows reading order, Esc closes. Focus is a 2 px solid white outline with a 2 px gap, distinct from the solid-border hover. egui's default blue focus is replaced.
- Volume slider: arrows ±1, PgUp/PgDn ±10, Home/End; its value is exposed to AccessKit.
- Glyphs `◌`, `×` and the gear must render in the shipped font: check egui's bundled Hack first, or ship a monospace font that has them, or draw them as shapes.

## Build and delivery

- Rust stable, `windows` crate (WinRT + Win32 Core Audio), `eframe`/`egui`, a tray crate (e.g. `tray-icon`), `serde_json`.
- Cross-compile from the Mac: `cargo xwin build --release --target x86_64-pc-windows-msvc`.
- A private GitHub repo `audio-sink`. GitHub doesn't allow private forks, so it's a fresh repo that credits v1 and v2 in the README and LICENSE. One Actions workflow builds the release `.exe` on tags.
- Logic that doesn't touch Windows (recovery policy, reconnect backoff, settings parsing) lives in plain Rust modules with unit tests that run on the Mac (`cargo test`).

## Output device per source (v0.2, approved 2026-12-12)

**Why:** the owner has two playback devices (headphones and speakers) and wants to choose where each source plays. Windows gives no supported way to route the Bluetooth sink's audio: it plays on the default playback device, and v2 found the per-app setting is often ignored.

**Approaches considered:**

| Approach | Trade-off | Verdict |
|---|---|---|
| **audio-sink plays the audio itself** | Reads the Bluetooth stream from the hidden "A2DP SNK" capture endpoint (WASAPI shared mode) and plays it on the chosen device, muting Windows' own copy. Only the Bluetooth audio moves. Adds a few ms of delay (low-latency mode, see below) and an audio pipeline to maintain. | **Picked by the owner** |
| Switch Windows' default output | Reliable, but moves every app on the PC, not just the source. | Rejected |
| Windows' hidden per-app output setting | Cheapest, but often ignored for the Bluetooth sink. | Rejected |

**Behaviour:**

- Each source remembers its output (owner's decision): `Windows default` or a specific playback device. Default for every source is `Windows default`, which keeps today's path with no extra delay.
- With a specific device chosen, audio-sink opens a shared-mode capture on the source's A2DP SNK endpoint and a shared-mode render on the chosen device relays packets on its own thread, and mutes Windows' loopback session for that source so nothing plays twice. Owner's requirement (2026-12-12): add as little delay as possible, even if that means rewriting components. So the relay uses Windows' low-latency shared mode (`IAudioClient3` at the engine's minimum period) on both ends, converts sample rate and channels itself with drift correction instead of using Windows' converter, keeps about two periods in flight, and runs at MMCSS "Pro Audio" priority. The target is about 6–10 ms added, measured and logged.
- The per-source volume applies to whichever path is playing: the loopback session in `Windows default`, audio-sink's own render session otherwise.
- If the chosen device disappears (unplugged, disabled), the source falls back to `Windows default` until the device comes back; the choice is kept.
- Silent-audio recovery keeps working: audio-sink owns the loopback mute while relaying, so it isn't mistaken for the user's mute, and a restart also restarts the relay's capture stream. Whether that is enough to clear a stalled path is a hardware check.
- Switching output while playing takes effect immediately.

**UI:** under the volume slider, a row `Output  [Speakers ▾]`. The list shows `<current default name> · Windows default` then every active playback device by its Windows name, refreshed each time the popup opens. A saved device that is unplugged stays in the list as `<name> (unplugged)`, selected but not clickable, and the closed field reads `<name> unplugged · using <default name>`. Same 1-bit style: dotted box, square corners, the open list drawn as dotted-ruled rows.

**Also in v0.2:** the app version comes from the release tag (the release workflow fails if `Cargo.toml` and the tag disagree), and the Settings footer becomes `v0.2.0 · Credits`, where Credits reveals the attribution line.

**Left to the builder:** relay buffer sizes within the latency target; how the endpoint list is refreshed beyond popup open.

## Left to the builder

- Module layout, threading model (WinRT async vs. a worker thread), and how the popup window is created, kept warm, hidden, and positioned next to the tray.
- Exact backoff numbers within the shape above.
- Which monospace font ships in the exe (egui's bundled Hack is fine) and the exact type sizes.
- The exact loudness scale of the history band.
- Log format and rotation size.
