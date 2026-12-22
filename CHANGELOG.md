# Changelog

What changed in each release of audio-sink. The section for a version becomes its GitHub release notes.

Every line starts with its type: `feat:` new behaviour, `bugfix:` something that was broken now works, `perf:` faster or lower delay, `deps:` dependency updates, `docs:` documentation, `chore:` housekeeping, logging and build changes, `security:` security fixes. The release build stops if a line in the version's section doesn't.

## [1.7.0] - 2026-12-22

- feat: **Disconnect** replaces **Turn off**. After it, every device is listed the same way and nothing connects on its own, even after a restart, until you click **Connect** on one of them. If the last device you used was turned off, audio-sink starts disconnected after the update. Any other device you had turned off can connect on its own again.

## [1.6.0] - 2026-12-21

- feat: **Even out loudness** is now set per device, with a checkbox under Output while the device plays. It moved there from Settings. If you had it on, it stays on for every device you've already paired, and new devices start with it off. If audio-sink can't even out the sound, a line under the checkbox says so.
- bugfix: when the chosen output is unplugged and Windows default fails too, the Output field says "unplugged" instead of "not responding".
- bugfix: tooltips in the popup wrap to its width. A long one used to be cut off.
- feat: **Mute** with **Ctrl+Alt+M** from any app, from the tray menu, or with a button beside the volume. The device stays connected and keeps its volume, a short dropout doesn't unmute it, and the tray icon shows a cross while it's muted. If another app already uses the keys, Settings says so.
- bugfix: the tray icon follows a Windows theme change right away. It used to keep its colour until the next start, so it could be black on a dark taskbar.
- chore: releases start from a **Run workflow** button on GitHub, which creates the version tag itself. Pushing a tag no longer releases.
- deps: egui and eframe 0.38.0 → 0.38.1.

## [1.5.0] - 2026-12-14

- feat: **Update in place**: when a newer release is out, the Settings footer shows **Update to v<x.y.z>** in place of the link to the release page. One click downloads the new `audio-sink.exe` from GitHub, checks it against the release's sha256, swaps it in at the same path and restarts on it, a cut of about a second. If the download or the check fails, the footer says `Update failed, retry` and the running version keeps playing.

## [1.4.0] - 2026-12-14

- perf: a device playing through a chosen output has about 4 ms less delay (about 26 ms instead of 30 on the devices tested). The queue and the playback buffer are now sized for the way Windows takes sound from the buffer, a whole period at a time, and the sample-rate converter no longer holds back part of each Bluetooth packet. `queue_ms` and `buffer_ms` in `settings.json` still override this.
- chore: the relay's 5-second log line now counts the sample-rate converter in its delay. It used to leave it out, so a logged 28 ms was really about 30. The start line also shows each device's stream latency and its exclusive-mode minimum period.

## [1.3.0] - 2026-12-13

- feat: **Check for updates** in Settings: audio-sink asks GitHub for the latest release at launch and once a day, and shows `v<x.y.z> available` in the Settings footer with a link to the release page. The footer also has a **Check for updates** button.

## [1.2.0] - 2026-12-13

- feat: **Even out loudness** in Settings: a compressor that brings quiet dialogue up and holds loud scenes down, on any output. On Windows default it routes the sound through audio-sink while it is on, which adds a few milliseconds of delay.
- chore: Dependabot checks the Rust crates and GitHub Actions weekly, and every pull request is built and tested on Windows.
- deps: actions/checkout 4 → 7 in the build workflows.

## [1.1.1] - 2026-12-13

- bugfix: audio-sink.exe now carries its name, version and description, so Windows shows it as "audio-sink" in Task Manager's startup apps and in the file's properties.
- chore: every launch is logged from the first moment, including whether it came from signing in to Windows, and the log records why if the window can't open or the app crashes. This is to track down audio-sink not appearing after sign-in.

## [1.1.0] - 2026-12-13

- feat: **Show this PC as a speaker** in Settings, for TVs and streaming sticks that only list speakers when pairing. It changes the PC's Bluetooth device class to audio/loudspeaker after one admin prompt, and unticking it restores the original class. Restart the PC to finish. "No paired sources" links to it.

## [1.0.0] - 2026-12-13

- feat: audio-sink 1.0.0, the first official release. It brings together everything from the 0.x test builds: paired devices that connect on their own and play through your PC, a per-device output choice with a low-delay relay, per-device volume, silent-audio recovery, and the sink icon.
- bugfix: the Output list no longer shows the default device twice. Its first choice reads "Windows default", and each playback device is listed once by its own name.

## [0.2.5] - 2026-12-13

- feat: the Output list opens as a real dropdown over the popup instead of pushing everything down and resizing the window.
- bugfix: when audio-sink can't reach the last device at startup (for example the TV is off), it waits quietly for the device instead of showing "reconnecting" for about a minute.
- bugfix: no reconnect attempts run while Bluetooth is turned off.
- bugfix: dragging the volume slider saves the setting at most once a second instead of on every frame. The final value is always kept.
- bugfix: quitting while a device plays through a chosen output releases Windows' own copy of the sound at its saved volume and writes settings before exiting.
- bugfix: opening audio-sink while it is already running brings its popup to the front with keyboard focus.
- bugfix: a device renamed in Windows shows its new name without reconnecting.
- bugfix: a mono playback device hears both channels mixed together instead of only the left one.
- bugfix: converting between sample rates no longer dulls the treble: flat to 15 kHz (it lost about 2 dB there before), for about 0.7 ms more delay.
- bugfix: on Windows default, changing the Windows default playback device keeps that device's audio-sink volume instead of jumping to full volume.
- feat: audio-sink has its own icon, "the sink": a speaker receiving sound waves, in the app's black-and-white dithered style. It shows on the exe, in the Start menu, Task Manager and Alt+Tab, and the tray icon uses the same mark.

## [0.2.4] - 2026-12-13

- bugfix: the loudness band shows quiet sound. Its height now follows decibels over a 60 dB range instead of the raw level, so a source playing well below full scale no longer looks like silence.
- chore: the relay's 5-second log line and the popup's engine line include the loudest level in dBFS, so a flat band can be told apart from a quiet source.

## [0.2.3] - 2026-12-13

- bugfix: the loudness band under the title moves again while a device plays through a chosen output. It now measures the sound audio-sink is relaying.
- bugfix: changing the Windows default playback device while a device plays through a chosen output no longer plays the sound on both. audio-sink keeps every Windows copy of that device's sound muted, on every playback device, within a second.
- bugfix: emoji in device names no longer draw as a box. Names are shown without them, so "Chris' iPhone📱" reads "Chris' iPhone".

## [0.2.2] - 2026-12-13

- perf: a device playing through a chosen output has about 9 ms less delay (about 28 ms instead of 37 on the devices tested). The relay keeps one Bluetooth packet queued instead of about one and a half, and fills the playback buffer one period plus 3 ms ahead instead of two periods. `queue_ms` and `buffer_ms` in `settings.json` still override this.

## [0.2.1] - 2026-12-13

- feat: when a device plays through a chosen output, the log gets a line every 5 seconds while the popup is open: the estimated delay, how full the buffers are, and any dropouts. A line is also written whenever a dropout happens, even with the popup closed.
- feat: two optional settings for testing smaller buffers, set by hand in `settings.json` (`"relay": {"queue_ms": 10, "buffer_ms": 10}`) and read when audio-sink starts. Leave them out to use the defaults.
- chore: the relay's start line in the log lists the full range of audio periods each device supports.

## [0.2.0] - 2026-12-12

- feat: **Output** picker under the volume slider. Each paired device can play through Windows default or through a specific playback device, such as headphones, and it keeps its choice.
- feat: on a specific device, audio-sink plays the sound itself with the lowest-latency audio mode Windows offers on both ends, and corrects small clock differences between them. The log shows the measured delay while the popup is open.
- feat: if the chosen device is unplugged or stops responding, the sound goes back to Windows default at that device's saved volume, and the Output field says what is playing where. audio-sink tries the device again after 30 seconds, or right away when you press **Restart audio**.
- feat: the Settings footer reads "v0.2.0 · Credits". **Credits** shows the projects audio-sink is based on.
- bugfix: the version in Settings matches the release. The release build fails if they differ.

## [0.1.5] - 2026-12-12

- bugfix: clicking the tray icon while the popup is open closes it again.

## [0.1.4] - 2026-12-12

- feat: audio-sink starts quietly in the tray without opening its window.
- bugfix: **Open** and **Settings** from the tray menu open the popup next to the tray, on the same monitor, as a left click does.
- bugfix: a popup taller than the screen no longer crashes the app.

## [0.1.3] - 2026-12-12

- bugfix: the mouse cursor no longer lags while the popup is open on displays using G-Sync or another variable refresh rate.
- bugfix: one click on the tray icon opens the popup once.
- perf: the popup no longer redraws while it is hidden.

## [0.1.2] - 2026-12-12

- feat: the band under the title is a scrolling loudness graph: newest sound on the right, taller means louder, a dotted line means silence.
- feat: each device row has one action: **Switch** while something is playing, otherwise **Connect**, which also turns a turned-off device back on. A turned-off device says so in grey.
- bugfix: the popup fits its content without resizing over and over.

## [0.1.1] - 2026-12-12

- chore: wording covers any paired device instead of only a Fire TV.

## [0.1.0] - 2026-12-12

- feat: first release, a Rust rewrite of AudioPlaybackConnector that lives in the tray.
- feat: paired devices can connect on their own and play through the PC speakers.
- feat: the device that is playing keeps the speaker, and other devices wait until it stops.
- feat: silent-audio recovery, ported from AudioPlaybackConnector2.
- feat: a short reconnect after a drop: about a minute of retries, then audio-sink waits quietly.
- feat: per-device volume, separate from the Windows volume mixer.
- feat: **Turn off** disconnects a device and keeps it off, across restarts, until you connect it again.
- feat: start with Windows.
- feat: audio-sink never shows a Windows notification.

[1.7.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.7.0
[1.6.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.6.0
[1.5.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.5.0
[1.4.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.4.0
[1.3.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0
[1.2.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.2.0
[1.1.1]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.1.1
[1.1.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.1.0
[1.0.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v1.0.0
[0.2.5]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.5
[0.2.4]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.4
[0.2.3]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.3
[0.2.2]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.2
[0.2.1]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.1
[0.2.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.2.0
[0.1.5]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.5
[0.1.4]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.4
[0.1.3]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.3
[0.1.2]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.2
[0.1.1]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.1
[0.1.0]: https://github.com/chrxsluu/audio-sink/releases/tag/v0.1.0
