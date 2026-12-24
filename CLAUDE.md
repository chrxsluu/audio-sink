# audio-sink

A Windows tray app in Rust and egui that plays a Bluetooth device's sound through the PC. It is developed on a Mac.

## Commands

- Tests: `cargo test`. On a Mac this doesn't even compile the Windows-only code: `src/win/`, `src/app.rs`, `src/tray.rs` and part of `src/main.rs`; the pull request check runs everything on Windows.
- Windows build: `cargo xwin build --release --target x86_64-pc-windows-msvc`
- See most popup states: `cargo run --example preview`, or `cargo run --example preview -- out.png` for an image (needs `ffmpeg`). It leaves some out, for example "Up to date", a failed update check and an unplugged output, so check `states()` in `examples/preview.rs` before you rely on it.
- Release: follow "Releasing" in `README.md`. The **release** workflow runs from `main`.

## Good to know

- Audio, Bluetooth and update code can only be proven on a Windows PC. Say what wasn't tested there.
- Every changelog line starts with its type: `feat:`, `bugfix:`, `perf:`, `deps:`, `docs:`, `chore:` or `security:`. The release stops on a line without one.
- `PRODUCT.md` says who the app is for and `DESIGN.md` how it looks.
- This repo is public.
