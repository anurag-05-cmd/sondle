# Sondle desktop appearance

The production player and the preview use the same Slint components. Change shared surfaces,
ink, spacing and animation durations in `ui/theme.slint`. Reusable controls are in
`ui/controls.slint`. The appearance editor lives in `ui/appearance.slint` and the Rust
adapter in `src/appearance.rs`. The Windows build generates ten icon sizes from
`ui/assets/sondle.svg`.

## Interaction

Open Settings → Appearance. Start with a theme, then choose an accent, gradient,
font and density. System mode follows the platform colour scheme. Install optional fonts
through Windows. Missing fonts fall back through the native renderer. Switch off
animations for immediate transitions. Windows animation preferences are read at startup.
A local settings change is saved after a short pause and again on normal shutdown.

Use Ctrl+, for Settings, Ctrl+M for the mini player, Alt+Left and Alt+Right for history, Ctrl+K for search and Ctrl+J for the queue.
The panel icon collapses the sidebar. Small windows collapse it automatically.
Use Playing, Queue, Lyrics and Audio to change what appears above the controls. Drag
the left edge to resize. Pin the player to keep it open while browsing. Close it to
move the controls into an inset bar. Open the queue for history and queue tools.
Choose the list icon on a collection page to change layouts. Use the mini player
button beside the volume control to shrink the window, the pin to stay on top,
and Escape to restore the full player.

## Rendering and verification

The UI uses the Slint software renderer. The player, queue and compact view share
a single Rust playback session. Album suggestions use existing discovery and catalogue
records. Opening an album can require a provider request. Colour sampling visits at most
256 pixels of an already decoded thumbnail. Theme preferences remain local to the device.

The Windows candidate workflow checks the preview at narrow, normal and wide sizes.
It captures dark, light, Midnight, Appearance and mini player fixtures plus production
screens. The workflow also exercises keyboard control, row dragging, window restore,
audio and library persistence. See the workflow run for actual results.
