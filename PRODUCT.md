# Product

<!-- impeccable:product-schema 1 -->

## Platform

windows

## Stack
Rust + egui, one portable .exe (Windows tray app). Chosen by the user over C++ + Dear ImGui and a WebView2/Tauri UI.

## Users
One person (the owner). Sits at the Windows PC desk with a mouse at arm's length. Paired Bluetooth sources (a TV stick, a phone, a tablet) play through the PC's speakers, with the PC acting as an A2DP sink.

## Product Purpose
Make the PC a Bluetooth speaker for any paired source with zero babysitting. Success: the user never has to open the app for audio to work.

## Positioning
A private, maintained replacement for ysc3839/AudioPlaybackConnector, with the behaviour of N0ahTM/AudioPlaybackConnector2 and none of its Store/release machinery.

## Operating Context
- A paired device connects itself (incoming connections stay open).
- The app is opened only to switch device, disconnect completely, or change a device's own volume.
- Lives in the Windows tray; starts with Windows.

## Capabilities and Constraints
- Accepts incoming connections; connects the last device at startup unless disconnected; reconnects after unexpected drops with backoff; retries transient open failures.
- Detects silent-but-streaming connections and restarts the audio path (mute/unmute); manual "Restart audio".
- Disconnect = disconnect the device and let nothing connect until Connect is clicked on any device, persisting across restarts.
- One source plays at a time; picking another switches.
- Per-device volume, separate from Windows master volume, saved and re-applied on connect.
- Out of scope: Store/MSIX, installer, translations, crash-report system, telemetry, CLI.

## Evidence on Hand
None. No logo or brand assets exist.

## Product Principles
- Invisible when working: the popup is a control panel opened rarely, never a dashboard to watch.
- Fast: the popup appears instantly on click.
- One source at a time: the device that's playing gets the screen; the others are a short list.
- Nothing silently stuck: a disconnected app or a silent device is always visible and fixable in one click.
