# Sondle desktop

Listeners need to recognise a recording, start it and stay oriented when they browse away.
The orange S mark, original wordmark, artwork and timeline carry the identity. Preserve the
paths, proportions and rotation of both brand assets. Recolour only their fills or strokes.
Leave the title bar, resizing, keyboard conventions and window buttons to Windows.

## Direction

We considered a persistent three-pane player, a cover-led listening view and a dense library
with an optional inspector. Permanent panels squeezed titles on a laptop. A single large
cover made browsing slow. Use the dense library for selection, the cover-led view for
listening, and open the queue or lyrics on demand. The mini player keeps just the recording
and transport. No independent playback state.

[Ioana Mot’s player](https://dribbble.com/shots/24037680-Daily-UI-009-Music-Player) informed
the emphasis on one recording with quiet peripheral information. [Apple Music on Windows](https://support.apple.com/en-gb/guide/music-windows/mus71d7dcfce/windows)
informed the compact player. [Spotify desktop](https://newsroom.spotify.com/2023-06-20/spotify-desktop-experience-redesign-your-library-now-playing-views-customize/)
informed the collapsible library and contextual queue. Use these as interaction references.
Do not copy their artwork, icons or layouts.

## Tokens

Use the semantic properties in prototypes/studio-slint/ui/theme.slint. Values below are
logical pixels at 100% scale. Respect Windows display scaling.

| Token | Default | Light | Use |
| --- | --- | --- | --- |
| bg | #101011 | #f8f8fa | Workspace |
| rail | #161618 | #ffffff | Navigation, transport, inspector |
| panel | #1d1d20 | #eeeef2 | Inputs and popovers |
| text | #f7f7f8 | #171719 | Titles, body, metadata that identifies a recording |
| muted | #bcbcc4 | #575761 | Supporting metadata |
| accent | #ff701f | #b73b00 | Selection and focus |
| fill | #ff701f | #ff701f | Play and primary confirmation |
| on-accent | #17110f | #17110f | Ink over the default action |

- Body 14, row title 15, secondary 12–13, section 20, view 32–36. Use Segoe UI Variable
  by default, with installed font overrides. Let weights and alignment group related items.
- Base spacing 4. Related controls use 8–12, artwork gaps 18, page gutters 14–24.
  Row pitch 56, 65 or 74. Keep drag offsets and hit testing tied to the same pitch.
- Artwork corners 6–8. Round artist portraits. Use circles for play, swatches and switch
  knobs. Flat rows and text tabs carry dense data. Reserve outlines for input, focus or a
  panel boundary. Never nest elevated cards or put a decorative tile behind an album.
- Only the active view gets the strongest heading. Use a single filled action per task.
  Show count and duration together. Hide pagination for one page. Avoid welcome banners,
  KPI tiles, label strips above headings, glow, glass effects and invented activity.
- Normal text needs 4.5:1 contrast, large text and essential icons 3:1. Keep text away
  from unpredictable cover pixels. Draw selection with a shape as well as colour.
- Animate feedback for 100 ms and panels for 180 ms with ease-out. Keyboard navigation
  should be instant. Honour Windows reduced motion and the local switch. No background
  visualisers, blur, or ornamental looping effects.

## Views and checks

Home uses listening history, likes and catalogue records. Show a search action for a new
library. A missing cover gets the neutral record mark. Sample music and illustration assets
belong only in test fixtures. Search keeps category selection separate from text entry.
Playlist and queue actions live near the rows they affect. Now Playing prioritises the cover,
title and artist. Keep playback controls stable across pages. Settings live in the sidebar
footer. Search filters settings locally. Escape dismisses the foremost layer.

Use bounded models and instantiate long row content near the viewport. Reuse thumbnails.
Inspect native Windows captures in both modes and with keyboard, resize, missing art,
long names, queue, mini player and palette changes. Record snapshot time separately
from input-to-visible latency. Measure working set, private memory and process-tree peaks
separately. The acceptance ceiling is 150 MB for the complete runtime tree. A short CI
sample cannot establish a lifetime ceiling or prove the sub-20 MB playback goal.
