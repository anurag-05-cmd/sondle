# Sondle 0.2.0 for Windows x64

## Changelog

- New orange Sondle icon, dark and light appearances, system mode and eight colour presets. Open Settings → Appearance to adjust accents, gradients, installed fonts, row density, lyrics, animations and scale.
- Home brings recent and saved recordings together with mixes, album suggestions and artist searches. Sparse libraries keep a quick way to start listening.
- Switch between collection grids and lists, collapse the sidebar, and use Alt+Left or Alt+Right to return to a view.
- Follow the full-width timeline, preview a timestamp before seeking or switch to a compact player. Use Escape to return to the full window.

## Technical details

Sondle still uses native Rust, Slint software rendering and the same playback engine. The mini player uses the existing window. Artwork tints use a bounded sample from decoded thumbnails. Appearance settings stay on the device. Optional fonts use system fallback when missing. Existing libraries and session data remain in place.
