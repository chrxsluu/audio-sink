# Output Device per Source (v0.2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let each source play on a chosen playback device: either `Windows default`, today's path, or a specific device that audio-sink relays the Bluetooth audio to itself.

**Architecture:** The pure core gains a saved output per device and an `ApplyOutput` effect (engine, settings, view; tested on the Mac). A Windows `win::outputs` lists playback devices, and a `win::relay` thread copies the source's A2DP SNK capture stream to the chosen render endpoint through WASAPI shared mode. The engine thread decides relay vs Windows default from the saved choice and the live device list, and owns the loopback mute while relaying. The popup gets an `Output` dropdown under the volume slider.

**Tech Stack:** Rust, `windows` crate (Win32 Core Audio: `IAudioClient3`, `IAudioCaptureClient`, `IAudioRenderClient`, `IMMDeviceEnumerator`, `IPropertyStore`/`PKEY_Device_FriendlyName`; Avrt MMCSS), `rubato` (resampling), egui 0.38.

**Spec:** `docs/superpowers/specs/2026-12-12-audio-sink-design.md`, section "Output device per source (v0.2, approved 2026-12-12)".

**Branch:** `feat/output-device` (worktree `.claude/worktrees/feat-output-device`).

## Global Constraints

- The default for every source is `Windows default`, which is today's path with no relay and no extra delay.
- **The relay adds as little delay as possible** (owner, 2026-12-12: "the least amount of latency possible even if that means rewriting components"):
  - Both ends use `IAudioClient3::InitializeSharedAudioStream` at the engine's minimum period (`GetSharedModeEnginePeriod`), each in its endpoint's mix format. If `IAudioClient3` is unavailable, fall back to `IAudioClient::Initialize`, event-driven, with the smallest allowed buffer.
  - No `AUTOCONVERTPCM`, because it adds buffering for its own conversion. Sample-rate and channel conversion happen in-process with `rubato`, an async resampler whose ratio is nudged to correct clock drift.
  - The relay thread is registered with MMCSS "Pro Audio" and keeps about 2 render periods queued.
  - Target added delay is about 6–10 ms. The relay logs its measured latency.
- While relaying, the source's loopback session is muted by audio-sink (owned mute). Every path that stops the relay also unmutes it.
- If the chosen device is unavailable, the source plays on `Windows default`. The saved choice is kept.
- Copy is exact: row label `Output`; first option `Windows default (<default device name>)`; an unavailable saved choice shows `<name> (not available)`; the Settings footer reads `v<version> · Credits`, where Credits reveals `based on AudioPlaybackConnector (ysc3839) and AudioPlaybackConnector2 (N0ahTM), MIT`.
- `Cargo.toml` version is `0.2.0`. The release tag is `v0.2.0`, and the release workflow already checks that they match.
- Before every commit: `no-comments`, then `prune-tests` (RULE.md).

## Review Focus

1. **The chosen device is unplugged while playing:** sound moves to Windows default within about 1 s, the loopback session is unmuted, and nothing goes silent. Test: `view::tests::effective_output_falls_back_when_missing` (Task 2). The app-side fallback is on the hardware checklist.
2. **Switching between sources with different outputs:** the new source's output is applied as soon as it opens. Test: `engine::tests::opened_applies_saved_output` (Task 1).
3. **The app crashes or quits while relaying, leaving the loopback session muted:** next time that source connects on `Windows default`, the app unmutes it rather than treating it as the user's mute. Test: `engine::tests::opened_applies_saved_output` asserts `ApplyOutput { output: None }` is emitted on Opened (Task 1). The app unmutes on `None` (Task 5).
4. **Capture and render clocks or formats differ** (44.1 vs 48 kHz, and the Bluetooth clock drifting against the DAC): expect no pitch shift, no crackle and no slowly growing delay. Tests: `pipe::tests::*` (Task 4a).
5. **A silence restart while relaying:** the owned mute is not reported as the user's mute, and the restart also restarts the relay's capture stream. Hardware checklist.

---

### Task 1: Saved output and the ApplyOutput effect

**Files:** Modify `src/settings.rs`, `src/engine.rs` (tests in each).

**Interfaces:**
- Produces: `settings::OutputChoice { pub id: String, pub name: String }` (`Serialize, Deserialize, Clone, Debug, PartialEq`); `DeviceSettings.output: Option<OutputChoice>` (serde default `None`). `engine::Input::SetOutput { id: String, output: Option<OutputChoice> }`. `engine::Effect::ApplyOutput { id: String, output: Option<OutputChoice> }`.
- Rules: `Opened{id}` emits `ApplyOutput { id, output: saved }` **before** `ApplyVolume`, even when `saved` is `None`. `SetOutput` stores the choice, emits `Save`, and emits `ApplyOutput` only if that device is playing.

- [ ] **Step 1: Failing tests.**
  - `settings::tests::old_files_load_without_output`: `{"devices":{"fire":{"name":"TV","blocked":false,"volume":70}}}` loads with `output == None`.
  - `engine::tests::opened_applies_saved_output`:
    - The device has saved output `Some(OutputChoice{ id:"hp", name:"Headphones" })`, so `Opened` effects contain `ApplyOutput` with that choice, and its index is less than `ApplyVolume`'s.
    - For a device with no saved output, `Opened` contains `ApplyOutput { output: None }`.
  - `engine::tests::set_output_applies_only_to_playing`: on the playing device you get `[ApplyOutput, Save]`; on a non-playing device you get `[Save]`. Both store the choice.
- [ ] **Step 2:** Run `cargo test` and expect the new tests to fail (compile errors count).
- [ ] **Step 3:** Implement per Interfaces.
- [ ] **Step 4:** Run `cargo test` and expect everything to pass.
- [ ] **Step 5:** Commit `feat: saved output per source and ApplyOutput effect`.

### Task 2: Output choices in the view

**Files:** Modify `src/view.rs`.

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `view::OutputDevice { pub id: String, pub name: String }`.
  - `AudioState.outputs: Vec<OutputDevice>`, `AudioState.default_output: String` (the name).
  - `Screen::Current` gains `output: OutputView` with `pub struct OutputView { pub label: String, pub choices: Vec<(Option<OutputChoice>, String)> }`.
  - `pub fn effective_output(saved: Option<&OutputChoice>, outputs: &[OutputDevice]) -> Option<String>`.
- Labels:
  - `None` gives `Windows default (<default_output>)`.
  - A saved choice that is present gives its live name.
  - A saved choice that is missing gives `<saved name> (not available)`.
  - `choices` lists `(None, "Windows default (<default_output>)")` first, then every output as `(Some(OutputChoice{id,name}), name)`.

- [ ] **Step 1: Failing tests.**
  - `effective_output_falls_back_when_missing`: saved `hp`, present in the list → `Some("hp")`; not in the list → `None`; `None` saved → `None`.
  - `output_labels_match_spec`: covers the three label cases above, with the default name `Speakers` and the saved choice `Headphones`.
  - `output_choices_start_with_windows_default`: checks the order and labels.
- [ ] **Step 2:** Run `cargo test` and expect a failure.
- [ ] **Step 3:** Implement. Update the existing `Screen::Current` constructors in tests and in `examples/preview.rs`.
- [ ] **Step 4:** Run `cargo test` and expect it to pass.
- [ ] **Step 5:** Commit `feat: output choices in the view model`.

### Task 3: List playback devices (Windows)

**Files:** Create `src/win/outputs.rs`. Modify `src/win/mod.rs`, and the `windows` features in `Cargo.toml` (`Win32_UI_Shell_PropertiesSystem`, `Win32_Devices_FunctionDiscovery` for `PKEY_Device_FriendlyName`).

**Interfaces:**
- Produces: `win::outputs::list() -> (Vec<view::OutputDevice>, String)`. This returns active render endpoints (`EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)`) with their friendly names, plus the default endpoint's name (`GetDefaultAudioEndpoint(eRender, eConsole)`). It returns `(vec![], "")` on any failure.

- [ ] **Step 1:** Implement.
- [ ] **Step 2:** Run `cargo xwin check --target x86_64-pc-windows-msvc` and expect no errors or warnings.
- [ ] **Step 3:** Commit `feat: list playback devices`.

### Task 4a: Relay pipe (pure, low-latency core)

**Files:** Create `src/pipe.rs` (pure; tests in the file). Add `rubato` to `[dependencies]`.

**Interfaces:**
- Produces: `pipe::Pipe::new(in_rate: u32, in_channels: u16, out_rate: u32, out_channels: u16, target_frames: usize) -> Pipe`; `push(&mut self, interleaved: &[f32])`; `pull(&mut self, out: &mut [f32])` (silence on underrun); `queued_frames(&self) -> usize` (output-rate frames).
- Behaviour:
  - Channel map: mono goes to both channels, stereo to the first two of N, and N channels down to stereo by taking the first two.
  - Resample with `rubato` when the rates differ, adding at most one small chunk of internal delay.
  - Keep `queued_frames` near `target_frames` by nudging the resample ratio in proportion to the error, at most ±0.5%.
  - If the queue exceeds `4 × target_frames`, drop the oldest excess at once.

- [ ] **Step 1: Failing tests:**
  - `same_rate_passes_samples_through`: 48 kHz to 48 kHz stereo; pushed samples come out unchanged once the queue reaches its target.
  - `mono_input_fills_both_channels`.
  - `resampling_keeps_duration`: push 1 s of 44.1 kHz in 441-frame chunks and pull 48 kHz in 480-frame chunks; total non-silent frames pulled are within ±1% of 48000.
  - `queue_settles_near_target_under_drift`: pull at −0.2% against the push rate for 30 simulated seconds; after 5 s, `queued_frames` stays within `target ± target/2`.
  - `underrun_outputs_silence`.
  - `backlog_is_dropped`: push 1 s at once, then pull; the queue is ≤ 4 × target.
- [ ] **Step 2:** Run `cargo test pipe` and expect FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test` and expect everything to pass.
- [ ] **Step 5:** Commit `feat: low-latency relay pipe with drift-corrected resampling`.

### Task 4b: The relay (Windows)

**Files:** Create `src/win/relay.rs`. Modify `src/win/audio.rs`, and the `windows` crate features needed for MMCSS (`AvSetMmThreadCharacteristicsW`).

**Interfaces:**
- Consumes: `pipe::Pipe`.
- Produces:
  - `win::audio::Audio::capture_id(&self, device_id: &str) -> Option<String>`.
  - `win::relay::Relay::start(capture_id: &str, render_id: &str, volume: u8) -> windows::core::Result<Relay>`.
  - `Relay::set_volume(&self, volume: u8)`, `Relay::render_id(&self) -> &str`, `Relay::stalled(&self) -> bool`, `Relay::latency_ms(&self) -> f32`.
  - Dropping a `Relay` stops it.
- Behaviour:
  - The relay runs on one thread with MTA COM and MMCSS "Pro Audio".
  - Capture and render each use `IAudioClient3` with the minimum shared period (event callback), falling back as described in Global Constraints.
  - The thread waits on the capture, render and stop events:
    - **Capture event:** drain all packets into `Pipe::push`, writing silence for silent-flagged packets and converting 16-bit PCM to f32 when the mix format isn't float.
    - **Render event:** fill the free frames via `Pipe::pull`.
  - `target_frames` is 2 render periods.
  - Volume goes through the render client's `ISimpleAudioVolume`.
  - `stalled()` becomes true after 2 s without a capture event.
  - `latency_ms` is the capture period plus the queued frames plus the render padding, in ms. It is logged every 5 s while the popup is open.

- [ ] **Step 1:** Implement.
- [ ] **Step 2:** Run `cargo xwin check` and expect it to be clean.
- [ ] **Step 3:** Commit `feat: IAudioClient3 low-latency relay`.

### Task 5: Wire output selection into the engine thread

**Files:** Modify `src/app.rs`, `src/main.rs` (if `Snapshot` changes), `src/ui/mod.rs` (`UiCommand::SetOutput(String, Option<OutputChoice>)`).

**Interfaces:**
- Consumes: Tasks 1–4b.
- Behaviour, all on the engine thread:
  - **Device list:** `outputs` is refreshed with `win::outputs::list()` on `Visible(true)`, on `ApplyOutput`, and on every Tick.
  - **`reconcile()`** runs after every input and tick:
    - It compares the desired render target, `effective_output(saved, outputs)` for the playing device, with the current relay.
    - If they differ:
      - Stop any relay.
      - If the desired target is `Some(render)` and `capture_id` is known, start `Relay` and `set_mute(id, true)`; mark the mute as owned.
      - If the desired target is `None`, call `set_mute(id, false)`; it is unconditional, which also clears a stale mute left by a crash.
    - Also restart the relay if `stalled()`.
  - **Volume:** apply it to the relay if one is running, otherwise to the session as now.
  - **Recovery:** while the mute is owned, pass `session_muted = false` into `Recovery::step`. Map `Action::Mute` to dropping the relay and `Action::Unmute` to restarting it, so the session stays muted throughout.
  - **Stopping paths:** Quit, a playing-device change (`follow_playing`) and Suspend stop the relay and unmute the session.
  - **Snapshot:** the `AudioState` passed to the view carries `outputs` and `default_output`.
- [ ] **Step 1:** Implement.
- [ ] **Step 2:** Run `cargo xwin check` (clean) and `cargo test` (all pass).
- [ ] **Step 3:** Commit `feat: route a source to its chosen output`.

### Task 6: Output dropdown, credits footer, version

**Files:** Modify `src/ui/mod.rs`, `examples/preview.rs`, `Cargo.toml` (`version = "0.2.0"`).

- [ ] **Step 1: Dropdown.** Under the volume slider, add a row with the label `Output` (small, Mute Grey). Next to it, a dropdown button showing `output.label`, with a dotted border and a drawn chevron. Clicking it opens a list of `output.choices` as dotted-ruled rows; the current choice is in Ink White with a solid 1 px left mark, the rest are Mute Grey. Selecting a choice emits `UiCommand::SetOutput(id, choice)`. Use egui's popup (`egui::Popup` / `ui.menu`) for the open list. It must work from the keyboard (Enter opens, arrows move, Enter selects, Esc closes) and carry the AccessKit role `ComboBox` with the label `Output, <label>`.
- [ ] **Step 2: Footer.** Replace the footer with `v<version> · ` plus a `Credits` link. Clicking it shows the attribution line below in small Mute Grey; clicking again hides it.
- [ ] **Step 3: Preview.** Add a `Output open` state to the preview showing the open list with `Windows default (Speakers)`, `Speakers`, `Headphones`. Capture `.impeccable/review/states.png` and check it against the spec's 1-bit rules.
- [ ] **Step 4:** Run `cargo test`, `cargo xwin build --release …`, and `cargo build --example preview`, and expect all to be clean.
- [ ] **Step 5:** Commit `feat: output dropdown, credits footer, v0.2.0`.

### Task 7: Docs, reviews, release

- [ ] **Step 1:** Update README (an Output section, and add the ~30–50 ms delay note) and DESIGN.md (the dropdown component), then re-render both Nord pages. Run the humanizer pass on the README.
- [ ] **Step 2:** Run the reviews: Intent (vigil) on the dropdown, the impeccable finish review on the preview, and a fresh whole-branch code review on opus with this plan's Review Focus. Fix Critical and Important findings with tests where testable.
- [ ] **Step 3:** Run `no-comments` and `prune-tests` over the branch. Merge to main, push, then tag `v0.2.0` and push the tag.
- [ ] **Step 4: Hardware checklist (owner).**
  - Choose Headphones for one source and Speakers for another.
  - Switching between sources follows each source's choice.
  - Unplugging the headphones falls back to the default within ~1 s.
  - Volume works in both modes.
  - The delay is acceptable for video.
  - A silence restart while relaying recovers.
  - After Quit, the source plays normally on Windows default.
