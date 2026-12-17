# Sondle listening workspace

The recording stays visible while the listener searches, edits a playlist or checks
what comes next. Leave the title bar, window controls, snap and keyboard conventions
to Windows. Keep the exact paths, rotation and proportions of the original Sondle mark
and wordmark. The orange disc is the only permanent area of brand colour.

## Decision

In [Ioana Mot’s music player](https://dribbble.com/shots/24037680-Daily-UI-009-Music-Player),
a dominant square cover, closely paired title and artist, small library and quiet
supporting information give the recording more weight than any section title.
The space immediately around the cover separates it from the controls. The queue
is readable without competing for first attention. Sondle applies that relationship
inside the player, leaving the full height of the window for browsing.
[Apple Music for Windows](https://support.apple.com/en-gb/guide/music-windows/mus71d7dcfce/windows)
and [Spotify desktop](https://newsroom.spotify.com/2023-06-20/spotify-desktop-experience-redesign-your-library-now-playing-views-customize/)
also informed the compact controls and collapsible library.

Three studies used the same seven recordings from Late night at 1366 × 768.

| Study | Composition | Decision |
| --- | --- | --- |
| A · Editorial | Horizontal links, 474 px left sleeve, serif title, transport under cover, facing track list | The artwork dominates even during editing. A separate step to reopen the library would interrupt browsing. |
| B · Listening workspace | Open library margin, full-height collection, inset player with interchangeable upper view and fixed lower transport | Selected. One large sleeve anchors the page and the controls stay in place through all four functions. The playlist and player have independent room to grow. |
| C · Precision | Top transport, horizontal library tabs, text table, queue line at bottom | Scans well but loses recognition by cover. The detached queue and small now-playing tile reduce the recording to metadata. |

The rejected Windows capture showed the first row at y=455, orange-brown panels,
a full-width seek line and a queue repeating the player. In B, that row begins at
y=264 at 100%. Playback and editing do not compete for the same vertical space.

## Shared rules

Use theme.slint and controls.slint. Measurements are logical pixels at 100% scale.

| Surface or ink | Graphite | Light | Purpose |
| --- | --- | --- | --- |
| bg | #121315 | #f8f8fa | One continuous library and navigation surface |
| rail | #191b1e | #ffffff | Recessed controls and menus |
| panel | #222429 | #eeeef2 | Inset player and focused inputs |
| text | #f7f7f8 | #171719 | Recording, heading, active item |
| muted | #bcbcc4 | #575761 | Artist, navigation and secondary text |
| fill | #ff793f | #ff793f | Solid play action with #17110f ink |
| accent | #ff793f | #b73b00 | Current track, focus and active indicator |
| selection | #34383f | #d9dce2 | Multi-selected rows |

Use the OS-installed Segoe UI Variable default and Windows fallback. Its available
weights, familiar digits and multilingual fallback keep controls compact.
Manrope and Inter offer more geometric forms and are optional installed choices.
Do not redistribute system fonts. See [Microsoft font licensing](https://learn.microsoft.com/en-us/typography/fonts/font-faq)
and [Manrope’s OFL](https://github.com/google/fonts/blob/main/ofl/manrope/OFL.txt).

| Role | Size / line box | Weight | Tracking |
| --- | --- | --- | --- |
| Collection display | 34 / 46 | 600 | −0.6 |
| Page | 30 / 46–47 | 600 | 0 |
| Playing title | 22 / 32 | 600 | −0.3 |
| Section | 20 / 32 | 600 | 0 |
| Track | 15 / 22 | 600 | 0 |
| Navigation | 14 / 37 | 500, active 600 | 0 |
| Artist and metadata | 13 / 20 | 400 | 0 |
| Elapsed and total time | 12 / 18 | 400 | 0 |

- Use a 4 px spacing unit, 8–12 px control gaps, 16 px player inset and 26 px page
  margins (14 compact). Standard line icons use an 18–20 px viewport and 1.65 stroke
  on a 24-unit grid. Use 34 px icon targets, 36 px Play and 46 px main transport.
  Use 5 px artwork corners, 8 px on a large sleeve, 6–9 px on controls and 18 px
  exclusively on the inset player. Circles identify play, portrait or switch handle.
- The collection header pairs a 116 px cover with title, count, duration and Play /
  Shuffle / More. Filter and sort share one 39 px strip. Row pitch is 50, 58 or 66.
  Hide the album column below 640. Keep track times right aligned. Drag, selection
  and pagination use the same row model and pitch as the visible list.
- Hover uses a neutral surface. Keyboard focus gets a 2 px ring. Pressed icons scale
  to 94%. Selection has a neutral fill. Playback has a narrow marker and accent title.
  Disabled controls reject input and dim to roughly 40%. Never paint an accent row.
- The player opens at 390 px. Drag its left edge within 320–480 and reserve at least
  612 px for content. Cap height at 816 and centre vertically on tall displays. Remember width and pin locally. Below 1170 with the player
  docked or below 880 in any mode, navigation becomes icons. Below 1060 use a
  transient workspace. Closed mode places the seek control below the transport
  inside an 88 px inset bar, capped at 1120 px. Now Playing can use the whole page.
- Announce verified updates for 15 seconds above the transport without taking
  focus. Keep a link above Settings until the offer changes. Hide notices during
  modal work, selection, dragging or a playback alert. Restart only on request.
- Give artwork the colour budget. No text on unpredictable artwork. Keep gradients
  optional. A single stationary vertical fade spans the top 72% of the shell.
  Fade the selected accent from 9% opacity (5.5% in light mode) to zero.
  Original uses near-black #060608 below the fade. OLED stays black. Keep
  panels and rows neutral. The Appearance switch also controls progress.
  Use neutral disabled controls. Catalogue rows without artwork may use a play glyph.
  On first launch show direct actions and recordings from the existing catalogue.
  Hold the full player closed until a song is selected or a module is requested.
  Feedback lasts 100 ms. Navigation and tab movement use 180 ms ease-out.
  Respect reduced motion and render on changes. No continuous visual effects.

## Review

Inspect the actual executable with studio-snapshots and review_windows.py at 1280 × 720,
1366 × 768 and 1920 × 1080. Use the same sample metadata and public recording
thumbnails across runs. Artwork stays out of source and packages. Exercise the
missing-cover case separately. Check originality (20%), composition (20%), typography
and spacing (15%), desktop usability (15%), component consistency (10%), modularity
(10%) and brand (10%). A weighted checklist determines where to spend review time.
A numerical rating cannot substitute for identifying and correcting a visible defect.

Use bounded models and instantiate long rows near the viewport. Reuse decoded
thumbnails. Compare software readback time separately from search-to-visible latency.
Record working set, private memory and tree peaks separately. The runtime ceiling is
150 MB for the complete process tree. A short CI sample cannot establish a lifetime
ceiling or demonstrate sub-20 MB sustained playback.
