# audio-sink

audio-sink turns a Windows PC into a Bluetooth speaker for any paired device that sends audio, like a TV stick or a phone. It sits in the tray and keeps the connection working on its own.

It's a rewrite of [AudioPlaybackConnector](https://github.com/ysc3839/AudioPlaybackConnector) by ysc3839 and takes its behaviour from [AudioPlaybackConnector2](https://github.com/N0ahTM/AudioPlaybackConnector2) by N0ahTM. Both are MIT-licensed.

## What it does

- Paired devices can connect on their own. Start playing on the device and the sound comes out of the PC without a click on the PC.
- If a device says it's playing but no sound reaches the PC, audio-sink restarts the audio path, up to three times, without reconnecting Bluetooth.
- If the link drops, it tries again for about a minute, then waits for the device to come back.
- Each device keeps its own volume, separate from the Windows volume, and gets it back every time it connects.
- It never shows notifications or plays sounds. Problems show on the tray icon and in the popup.
- It checks GitHub for a newer release at launch and once a day, contacting only api.github.com, and shows the result in Settings.

## Requirements

Windows 10 version 2004 or newer, a Bluetooth adapter that supports A2DP, and the device paired in Windows Bluetooth settings first.

## Install

1. Download `audio-sink.exe` from the latest release.
2. Put it somewhere it can stay, such as `%LOCALAPPDATA%\audio-sink\`, and run it. The exe isn't signed, so Windows SmartScreen asks once: choose **More info**, then **Run anyway**.

It starts with Windows from then on. To stop that, turn off **Start with Windows** in Settings.

Once it's installed, **Update to v<x>** in Settings replaces the exe in place and restarts it. The download comes only from GitHub and is checked against the release's sha256.

## Using it

Click the tray icon to open the popup:

- The device that's playing is at the top, with its volume, **Mute**, **Restart audio** and **Disconnect**.
- **Disconnect** ends the connection, and nothing connects on its own after that, even after a restart. Every paired device is then listed with **Connect**. Once you click one, devices can connect on their own again, as long as **Let devices connect on their own** is on in Settings. Until then, your devices play through their own speakers or whatever else they're connected to.
- Other paired devices are listed underneath. **Switch** moves playback to one of them. Only one device plays at a time, and the device that's playing keeps the speaker until it stops.

### Muting

**Ctrl+Alt+M** mutes the device that's playing, from any app, and pressing it again brings the sound back at the same volume. **Mute** in the popup and in the tray menu does the same. The device stays connected, and the tray icon shows a cross beside the speaker while it's muted.

Moving the volume slider also unmutes. If the link drops and comes back within about a minute, the device is still muted, as long as **Reconnect after a drop** is on. Switching to another device, **Disconnect**, turning Bluetooth off on the PC, quitting audio-sink or putting the PC to sleep ends the mute.

If another app already uses Ctrl+Alt+M, Settings says so. In Word and Google Docs those keys add a comment, and audio-sink takes them over while it's running. On keyboard layouts with an AltGr key, such as German, Windows treats AltGr+M as the same keys, so it mutes instead of typing a character.

### Choosing where a device plays

Under the volume slider, **Output** sets where that device's sound comes out. Each device remembers its own choice.

- **Windows default** plays through whatever Windows uses for sound. It adds no delay.
- Pick a specific device, such as headphones, and audio-sink plays that device's sound there itself, leaving everything else on your PC where it was. This adds some delay, about 26 ms on the devices tested so far. While the popup is open, the log shows the delay every 5 seconds. If the device stops responding, the sound goes back to Windows default and the Output field says so; audio-sink tries the device again after 30 seconds, or right away when you press Restart audio.

If the chosen device is unplugged, the sound moves to Windows default until it's back. The choice is kept.

The band under the title is a loudness graph of the last few seconds, with the newest sound on the right. Taller means louder, and a flat dotted line means silence.

Right-click the tray icon for **Open**, **Settings**, **Mute** and **Quit**.

### Evening out loudness

Tick **Even out loudness** under Output to bring quiet voices up and loud scenes down. Each device remembers its own setting, so it can be on for a TV and off for a phone. New devices start with it off.

On Windows default, audio-sink has to play the sound itself to do this, which adds a few milliseconds of delay. If it can't, the sound keeps playing as it is, a line under the checkbox says so, and audio-sink tries again every 30 seconds.

## Settings

| Setting | What it does | Default |
|---|---|---|
| Start with Windows | Runs audio-sink in the tray when you sign in | On |
| Let devices connect on their own | Paired devices can start playing without a click on the PC | On |
| Reconnect after a drop | Tries again for about a minute if the link drops | On |
| Fix silent audio | Restarts the sound when a device says it's playing but nothing comes through | On |

Settings and the log are kept in `%APPDATA%\audio-sink\`. **Open log folder** in Settings takes you there.

## If your device can't find this PC

Some TVs and streaming sticks, Fire TV among them, only list Bluetooth speakers and headphones when you pair audio, and Windows tells other devices it's a computer. To fix that, open Settings in audio-sink and tick **Show this PC as a speaker**. Windows asks for admin rights once, audio-sink changes the PC's Bluetooth device class to "audio / loudspeaker", and the Bluetooth settings page opens so the PC can be found. Restart the PC to finish (turning Bluetooth off and on may be enough), then pair from your device.

Untick it to put back the class your PC had before, and untick it before you delete audio-sink, since the change stays in Windows otherwise. The "No paired sources" screen links to the same option.

## Building

audio-sink builds from macOS or Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin):

```bash
cargo test
cargo xwin build --release --target x86_64-pc-windows-msvc
```

`cargo run --example preview` draws every popup state in one window, and `cargo run --example preview -- out.png` saves it as an image (this needs `ffmpeg`).

## Releasing

1. Set `version` in `Cargo.toml`.
2. In [CHANGELOG.md](CHANGELOG.md), rename `## [Unreleased]` to `## [x.y.z] - date`, or add that section if there isn't one. It has one line per change, each starting with its type (`feat:`, `bugfix:`, `perf:`, `deps:`, `docs:`, `chore:` or `security:`).
3. Merge that to `main`, then on GitHub open **Actions**, pick **release** and click **Run workflow** on `main`. It builds the exe, tags that commit `vx.y.z` and publishes the release with the changelog section as its notes. It stops before building if the run isn't on `main`, the version isn't in `x.y.z` form, the tag already exists, the changelog has no section for the version, or a line in it has no type.

Dependabot checks the Rust crates and the GitHub Actions once a week and opens a pull request for updates. Every pull request is built and tested on Windows; merge it only when that check passes. Note merged updates in the next release's changelog with a `deps:` line.

## Licence

MIT. See [LICENSE](LICENSE). The bundled Hack Bold font is under its own licence in [assets/fonts/LICENSE-Hack.md](assets/fonts/LICENSE-Hack.md).
