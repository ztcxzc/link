# Windows host: design specification

Read from the exported Stitch code and measured in the rendered screens at 1280x800. Units are
effective pixels.

## Colours

| Token | Value | Use |
|---|---|---|
| window-bg | #141617 | Window background |
| panel-surface | #1B1E20 | Title bar, navigation, status bar, tables |
| raised-surface | #24282B | Selected row or item |
| hairline | #30353A | 1 px borders and dividers |
| text-primary | #E6E8E9 | Main text |
| text-secondary | #9BA3A9 | Labels, table headers |
| text-disabled | #5F676D | Disabled controls |
| accent | #7DB3D9 | Primary action, selection, main chart line |
| on-accent | #141617 | Text on accent |
| status-ok / caution / fault | #6FB58A / #D9A94E / #D9675F | State only |

## Type

Barlow for interface text, IBM Plex Mono for numbers, addresses, codes and units.

| Token | Size / line height | Weight |
|---|---|---|
| page-title | 22 / 28 | 600 |
| section-title | 15 / 20 | 600 |
| body, body-medium | 14 / 20 | 400, 500 |
| body-explanatory | 14 / 1.55 | 400 |
| caption, caption-medium | 12 / 16 | 400, 500 |
| readout-lg | 28 / 32 mono | 500 |
| readout-md | 18 / 24 mono | 500 |
| mono-body, mono-caption | 14 / 20, 12 / 16 mono | 400 |

## Spacing, shape, motion

- Spacing: 4, 8, 16, 24, 32. Corner radius: 3 (2 for the smallest elements). No shadows or gradients.
- State change 80 ms linear. Dialog 120 ms ease-out.

## Window frame

| Part | Size |
|---|---|
| Title bar | 36 high, 16 side padding |
| Navigation | 208 wide; items 36 high, padding 8 / 16; selected item uses raised-surface and accent text |
| Status bar | 28 high, 16 side padding |
| Page footer (Streaming) | 63 high, padding 16 / 24 |
| Readout column (Performance) | 260 wide |

## Components

| Component | Specification |
|---|---|
| Primary button | 30 high, padding 4 / 16, body-medium, accent fill, on-accent text |
| Secondary button | 30 high, padding 4 / 16, body-medium, hairline border, no fill |
| Status bar End session | 18 high, padding 0 / 8, caption-medium, fault text and border |
| Option button | 26 high, padding 4 / 16, mono-caption, hairline border; accent border and text when selected |
| Toggle | 20 high, accent fill when on |
| Table header | 33 high (25 in dense tables), caption-medium, text-secondary |
| Table row | 37 high (25 or 29 in dense tables), hairline above |
| Profile list item | 72 high, padding 16 |
| Chart | 1.5 px line, hairline grid, dashed target line, no fill |

## Screens

| # | Screen | State covered |
|---|---|---|
| 01 | Dashboard | Active session |
| 02 | Dashboard | Idle; values show a dash |
| 03 | Connection | Active |
| 04 | Connection approval | Waiting for the owner |
| 05 | Network | Results and findings |
| 06 | Streaming | Editing, with unsupported options disabled |
| 07 | Encoder | Benchmark results |
| 08 | Performance | Live charts with cursor |
| 09 | Devices | Connected and offline devices |
| 10 | Security | Pairing code active |
| 11 | File transfer | Active, finished and paused |
| 12 | Diagnostics | One failed check |
| 13 | Settings | Normal |
| 14 | Dashboard | Reconnecting |
| 15 | Devices | Empty |
| 16 | File transfer | Empty |
| 17 | Encoder | Failed, fallback active |
| 18 | Tray menu | Session active |

## Navigation

The left list switches pages in place. The approval dialog opens over any page. Closing the window
keeps the host running in the tray while a session is active.

## Added after the design

Settings has one more group, "When the tablet connects", in the same style as the others: "Fit this display
to the tablet" (on) and "Open this window" (off).

## Rules from the measurements

- AV1 appears on screens 06, 07 and 17. The Ally can encode it, but the HONOR Pad 9 cannot decode it
  in hardware, so show it as unavailable for a tablet without an AV1 decoder and name that reason.
