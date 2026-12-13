---
version: 1
slug: "src-ui-mod-rs"
primary_target: "src/ui/mod.rs"
related_targets: []
---

# Surface brief: audio-sink tray popup

Scope: the tray popup (main view + settings view), native egui on Windows. Mode: Operate.
Audience and job: the owner, at the desk with a mouse, opens it rarely to switch source, turn a device off, or set its volume. Success: never needing to open it.
Constraints: no notifications or sounds; English; keyboard + AccessKit; 340 px wide.

## Direction contract

THESIS: A 1-bit control panel opened rarely; the dither band is proof that sound is flowing. Refuses the Windows-flyout default (mica, rounded cards, blue accent).
OWN-WORLD: Black #000000 ground, white #ffffff monospace (two weights), mute #9a9a9a, 1 px dotted horizontal rules, square corners, no shadows or transitions. Amber #ffb000 ◌ = in progress; red #f5666e × = off/problem; paper #ededed PLAYING chip with black text.
STORY: The owner sees at a glance what's playing and that sound is really coming through, fixes or changes it with one click, and closes it.
FIRST VIEWPORT: Header "audio-sink" + square gear; full-bleed 18 px Bayer dither meter; device name 20 px bold; status line (chip or glyph + words); dotted-track volume slider with square thumb and number; two dotted-border buttons Restart audio / Turn off; "Switch to" label and dotted-ruled rows (name, status, underlined action).
FORM: user-pinned direction (the owner's trend 1-bit world), overriding the roll; seed: seed:57a9b0e11d0256ba (overridden by the user).
FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
