---
name: audio-sink
description: A 1-bit tray control panel that proves sound is flowing.
colors:
  ink-white: "#ffffff"
  black-ground: "#000000"
  mute-grey: "#9a9a9a"
  signal-amber: "#ffb000"
  fault-red: "#f5666e"
  paper-chip: "#ededed"
typography:
  headline:
    fontFamily: "Hack Bold, Hack, monospace"
    fontSize: "20px"
    fontWeight: 700
  title:
    fontFamily: "Hack Bold, Hack, monospace"
    fontSize: "14px"
    fontWeight: 700
  body:
    fontFamily: "Hack, monospace"
    fontSize: "14px"
    fontWeight: 400
  label:
    fontFamily: "Hack, monospace"
    fontSize: "12px"
    fontWeight: 400
  chip:
    fontFamily: "Hack Bold, Hack, monospace"
    fontSize: "12px"
    fontWeight: 700
rounded:
  none: "0px"
spacing:
  hair: "2px"
  tight: "6px"
  gutter: "8px"
  step: "10px"
  group: "14px"
  section: "16px"
  block: "18px"
components:
  button:
    backgroundColor: "{colors.black-ground}"
    textColor: "{colors.ink-white}"
    typography: "{typography.body}"
    rounded: "{rounded.none}"
    height: "36px"
  button-busy:
    backgroundColor: "{colors.ink-white}"
    textColor: "{colors.black-ground}"
    rounded: "{rounded.none}"
    height: "36px"
  icon-button:
    backgroundColor: "{colors.black-ground}"
    textColor: "{colors.ink-white}"
    rounded: "{rounded.none}"
    size: "28px"
  text-link:
    textColor: "{colors.mute-grey}"
    typography: "{typography.body}"
  text-link-hover:
    textColor: "{colors.ink-white}"
  playing-chip:
    backgroundColor: "{colors.paper-chip}"
    textColor: "{colors.black-ground}"
    typography: "{typography.chip}"
    rounded: "{rounded.none}"
    padding: "1px 6px"
  checkbox:
    backgroundColor: "{colors.black-ground}"
    textColor: "{colors.ink-white}"
    rounded: "{rounded.none}"
    size: "16px"
  device-row:
    textColor: "{colors.ink-white}"
    typography: "{typography.body}"
    padding: "8px 0"
  popup:
    backgroundColor: "{colors.black-ground}"
    textColor: "{colors.ink-white}"
    rounded: "{rounded.none}"
    width: "340px"
    padding: "14px 16px 16px"
---

# Design System: audio-sink

## Overview

**Creative North Star: "The 1-Bit Control Panel"**

audio-sink is a black panel the owner opens rarely, reads at a glance, and closes. It is built from white monospace, dotted 1px lines, square corners and one band of ordered dither. That band is the meter, and it proves that sound is really coming through. The world deliberately rejects the Windows flyout default of mica, rounded cards and a blue accent.

Density is low and vertical: one column 340px wide, a heading, a status line, one slider, two buttons and a short ruled list. Hierarchy comes from size, weight and grey. Colour carries state and nothing else. Nothing transitions, and the meter is the only thing that moves.

**Key Characteristics:**
- Black ground, white Hack in two weights, one grey.
- Dotted 1px lines at rest; solid only under the pointer, for focus, and for value marks (slider fill and thumb, checkbox, link underline).
- Square everywhere; no shadows, no fills behind content.
- Amber and red are state signals, always paired with words.
- A full-bleed 18px Bayer dither meter under the header.

## Colors

A 1-bit palette: black and white do the work, one grey recedes, and three signal colours speak only for state.

### Primary
- **Ink White** (ink-white): all primary text, every rule and border, the meter's lit cells, the slider, the checkbox, the focus ring, and the busy button's fill.

### Secondary
- **Signal Amber** (signal-amber): "in progress" (resuming, reconnecting, switching, silent and restarting). Status words appear bold beside a dotted ring. Contrast on black is 11.5:1.

### Tertiary
- **Fault Red** (fault-red): a problem that needs the owner (still silent after 3 restarts, Bluetooth off). Status words appear bold beside a cross, and the Bluetooth-off heading uses it. Being disconnected on purpose is not a problem and stays grey. Contrast on black is 7.0:1.

### Neutral
- **Black Ground** (black-ground): the panel, every control's resting fill, the meter's unlit cells, and text on the chip and the busy button.
- **Mute Grey** (mute-grey): normal-tone status ("disconnected until you click Connect", "quiet", "connected, idle", "muted"), field labels, hints, links at rest, the empty-state headings and the version line. Contrast on black is 7.5:1.
- **Paper Chip** (paper-chip): the fill of the PLAYING chip only. Black text on it is 17.9:1.

### Named Rules
**The Three Tones Rule.** Every status has one of three tones. Normal is Mute Grey regular with no mark. Progress is Signal Amber bold with the dotted ring. Problem is Fault Red bold with the cross. Nothing is coloured for decoration, emphasis or links.

**The Word First Rule.** A state is always spelled out in words. The ring, the cross and the colour reinforce the word and are never its only carrier; the accessible name carries the full sentence.

**The Paper Chip Rule.** The filled Paper Chip is for PLAYING alone. The one other inversion is the transient busy button ("Restarting…"), which fills with Ink White.

## Typography

**Display Font:** Hack Bold (bundled in assets/fonts)
**Body Font:** Hack (egui's built-in monospace, regular)

**Character:** One monospace family in two weights, so the panel reads like an instrument's readout. Every egui text style, Proportional included, is remapped to Hack.

### Hierarchy
- **Headline** (700, 20px): the device name or the empty-state heading ("Nothing playing", "No paired sources", "Bluetooth is off"). Single line, truncated to fit.
- **Title** (700, 14px): the "audio-sink" and "Settings" headers, the volume number, and Progress and Problem status words.
- **Body** (400, 14px): button labels, row names, links, normal status words, checkbox titles.
- **Label** (400, 12px): mute field labels directly above a list ("Switch to", "Sources"), checkbox hints, the version line.
- **Chip** (700, 12px, uppercase): PLAYING only.

### Named Rules
**The One Face Rule.** One family, two weights (400 and 700). Hierarchy comes from size, weight and grey, never from a second face.

**The Field Label Rule.** A small grey label names the list directly beneath it. It is never set above a heading as a decorative kicker.

## Layout

A single fixed column: the popup is 340px wide with 16px side padding (14px top), leaving a 308px content column. Horizontal gaps between items are 8px, and vertical item spacing is zero, so every vertical gap is explicit. Gaps of 2px separate a heading from its status line, 6px a field label from its list, and 8px pad each list row above and below. The header sits 10px above the meter, and the heading 14px below it. 16px separate control groups, and 18px come before a list. Buttons are 36px tall, the header row and icon buttons 28px. Paired buttons split the width with an 8px gap. Each device row puts the name on the left, truncated, with status and action right-aligned in a 140px column. More than six rows scroll inside a 222px area with a 4px scrollbar.

## Elevation & Depth

Flat. There are no shadows; both window and popup shadows are set to none. Depth is never shown with layers or tonal fills. Grouping comes from dotted rules and spacing alone.

### Named Rules
**The No Layer Rule.** Nothing casts a shadow, floats or changes background to show depth. The only fills are value marks (slider, checkbox), the chip and the busy button.

## Shapes

Square everywhere (radius 0). Lines are 1px with a 2px dot pitch. The popup's edge, buttons and icon buttons carry a dotted 1px border at rest, which turns solid 1px on hover. Lists and the settings options are separated by dotted horizontal rules across the full column width. Focus is a solid 2px Ink White ring drawn 3px outside the control.

**The Dotted Rule Rule.** Separation at rest is a dotted 1px line. Between content, rules run horizontal only; dotted boxes belong to the popup's edge and to controls, never to groups of content.

**The Dither Rule.** Ordered Bayer 8×8 dither appears in one place: the meter, 170×9 cells drawn nearest-neighbour into the 340×18px band under the header, so each cell is 2px. It bleeds through the side padding to both edges of the popup. Never under text.

## Components

### Buttons
Dotted, square and quiet until touched.
- **Shape:** square, 36px tall, dotted 1px Ink White border on Black Ground, label in Body centred.
- **Hover / Focus:** border turns solid 1px; focus adds the 2px ring 3px outside. No transition.
- **Busy:** fills with Ink White and the label turns black ("Restarting…"). It is disabled and has no border.
- **Mute button:** 72×28px, at the right end of the volume row, with the same border behaviour. It reads "Mute" or "Unmute".
- **Icon button:** 28px square with the same border behaviour. It holds a painter-drawn gear or back chevron, never a font glyph.
- **App and tray mark ("the sink"):** a speaker on the right facing left, with sound waves arriving from the left. The nearest wave is solid and the next ones fade through 50% and 25% dither. It is drawn in code (`src/icon.rs`) and mirrors exactly top to bottom. The app icon puts it on a black tile with a dotted 1px edge (48px and up); at 32px and below it keeps two thin waves and drops the edge. The tray uses the mark without a tile, in white or black to suit the taskbar: the speaker alone when idle, waves while playing, a cross in place of the waves while muted, plus the amber and red status badges.

### Text Link
- **Style:** Body in Mute Grey with a solid 1px underline 1.5px below the text. It turns Ink White on hover or focus. Used for row actions ("Switch", "Connect") and settings actions.

### Chips
- **Style:** PLAYING in Chip type, black on Paper Chip, 6px by 1px padding, square. It leads the status line and is never interactive.

### Inputs / Fields
- **Volume slider:** a dotted 1px track. A solid 3px Ink White fill runs to the value, with a 10×16px square thumb, and the value is set in Title at the right in a 32px slot. Arrow keys step by 1, Page Up and Page Down by 10, Home and End jump to the ends. While muted, the track, fill, thumb and number turn Mute Grey and keep the saved value.
- **Checkbox:** a whole-row hit target. A 16px square has a solid 1px border and an 8px Ink White square inside when on. The title is in Body with a Label hint beneath in Mute Grey, and each option ends on a dotted rule.
- **Even out loudness row:** the same checkbox and title in a 28px row under Output, with no rule. The hint is a tooltip, shown on hover and on keyboard focus, and the accessible description. While it can't work, the row grows to 46px for a second line in 12px bold Signal Amber, led by the progress ring: "Not working right now, trying again".

### Status Line (signature)
Optional chip, then the tone mark, then the words in the tone's colour and weight. The marks are painted: the progress ring is eight 1.1px dots on a 4.5px radius; the problem cross is two 1.6px strokes. The copy is short and plain, mostly lowercase:
- **Normal:** PLAYING chip (optionally followed by "quiet"), "connected, idle", "muted", "disconnected until you click Connect" (the tray tooltip says "disconnected")
- **Progress:** "switching to {name}", "SILENT restarting (n/3)", "reconnecting (try n)" (followed by ", muted" when muted), "resuming"
- **Problem:** "still silent after 3 restarts", the "Bluetooth is off" heading

### Device Row (signature)
Name in Body Ink White on the left. On the right is one underlined action: "Switch" while something plays, otherwise "Connect". Rows sit between full-width dotted rules with 8px above and below.

### Output picker
A row under the volume slider. On the left is the label "Output" in Small Mute Grey. On the right, a 32px dropdown fills the rest of the row: a dotted border at rest and solid when hovered or open, the current choice in Body Ink White truncated with "…", and a drawn chevron. When open, the choices float in a layer over the content below, the same width as the field, on a black ground with a solid 1px Ink White border; the popup never changes size. The list opens upward when there is more room above, and scrolls when it is taller than the space it has. Rows are 28px, separated by inset dotted rules. The current choice is Ink White with the checkbox's 8px filled square on its left; the others are Mute Grey and turn Ink White on hover or focus. An unplugged saved choice stays listed and selected but can't be clicked. Clicking outside, choosing, or Esc closes the list, and Esc closes the list before it closes the popup. Tab and the arrow keys move through the choices.

### Meter (signature)
The 18px band is a scrolling loudness history: 170 columns of 2px, newest on the right, sampled about 20 times a second while the popup is open. Each column's height is the loudness in decibels over a 60 dB range (full height is full scale, the floor is -60 dBFS), and its top cell is Bayer-dithered. Silence is a dotted baseline (every other cell of the bottom row); columns not measured yet stay black. When nothing is connected the band is black. It is the only motion in the system, and it moves only because sound does; all other style animation time is zero.

## Do's and Don'ts

### Do:
- **Do** separate content with full-width dotted 1px horizontal rules (2px pitch).
- **Do** give every control a dotted border at rest that turns solid on hover, and the 2px focus ring 3px outside.
- **Do** spell every state in words, coloured by the Three Tones Rule, with the ring or cross beside Progress and Problem.
- **Do** keep type to Hack at 400 and 700, sized 20, 14 and 12px.
- **Do** let the meter bleed to both edges of the popup.

### Don't:
- **Don't** round a corner, add a shadow, or fill a content area with any colour but Black Ground.
- **Don't** use mica, translucency, rounded cards or a blue accent (the Windows flyout default this world refuses).
- **Don't** use Signal Amber, Fault Red or Paper Chip for decoration, emphasis or links.
- **Don't** add transitions or a second moving element; the meter is the only motion.
- **Don't** put dither anywhere but the meter band, and never under text.
- **Don't** draw an icon with a font glyph or emoji; marks are painted shapes.
