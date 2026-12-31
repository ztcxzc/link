# Android client: design specification

Second design, made after the owner found the first one ugly. The first looked like a measuring
instrument: tables, hairlines, small grey text. This one is built around one large picture of the PC's
desktop, few words, and one obvious action per screen.

Read from the exported Stitch code in `android/`. Units are dp, and sp for text. The screens are drawn at
1280x800; the tablet's own layout size is 1205x753, so the picture and the gaps shrink, and nothing else.

## Colours

| Token | Value | Used for |
|---|---|---|
| surface | #0E0F11 | Page background, keyboard background |
| surface-raised | #1A1C20 | Panels, toolbar, menus, number keys |
| surface-elevated | #24272C | Second-rank buttons, round buttons, keyboard keys |
| pressed | #32363D | Any of the above while touched; selected part of a choice |
| on-surface / muted / disabled | #F4F5F6 / #A3A8B0 / #6A7079 | Text and icons |
| primary / on-primary | #5EB1FF / #0E0F11 | The one main button, active states, progress, chart lines |
| success | #5BD08B | A dot, and "Arrived safely" |
| danger | #FF6B61 | Leave, remove, failure |
| veil | black at 70 % | Over the last picture while connecting |

## Type: Schibsted Grotesk

| Token | Size / line height | Weight |
|---|---|---|
| screen-title | 40 / 48, spacing -0.5 | 600 |
| fact | 32 / 40, spacing -0.25 | 600 |
| panel-title | 22 / 28, spacing -0.2 | 600 |
| body | 17 / 26 | 400 |
| nav | 17 / 24 | 500 |
| button | 17 / 22 | 600 |
| small | 14 / 20 | 500 |

Nothing is smaller than 14. Figures have equal widths, so changing numbers do not jump.

## Spacing, shape, motion

- Spacing 4, 8, 16, 24, 32, 48. Page margin 48. Top bar 72.
- Corners: 16 for pictures and panels, 12 for buttons and boxes, 8 for keyboard keys; round only for icon
  buttons, dots and progress lines. No gradients, shadows, blur or lines between rows.
- State change 120 ms ease-out. Toolbar 200 ms, cubic-bezier(0.2, 0, 0, 1).

## Parts

| Part | Specification |
|---|---|
| Button | 56 high; accent, elevated, or text only |
| Round button | 56, icon 24 with a 1.75 line |
| Switch | 56x32, knob 24; the whole row reacts |
| Calm page | Words in a 400 wide column, picture or panel of 740:462 on the right |
| List row | 72 high, or 80 with an explanation |
| Toolbar | Eight round buttons, 24 above the bottom edge |
| Menu | 360 wide (More: 320), 16 above the toolbar |

## Screens

| # | Screen | State |
|---|---|---|
| 01 | PC | Found, ready to open |
| 02 | PC | Not found |
| 03 | Connecting | |
| 04 | Desktop | Toolbar open |
| 05 | Desktop | Quality menu |
| 06 | Files | Sending, received |
| 07 | Connection | Measured |
| 08 | Settings | General |
| 09 | Pairing | Code entry |
| 10 | Desktop | Keyboard |
| 11 | Desktop | Connection lost |
| 12 | PC | Could not connect |
| 13 | Desktop | More menu |

## Navigation

- Opening the app opens the desktop, if a paired PC is on the network and "Connect automatically" is on.
- Tabs switch between PC, Files, Connection and Settings.
- On the desktop, a slim grip at the right edge or Android's Back opens the toolbar. Touching the desktop
  closes it. It opens by itself the very first time.
- Leave ends the session. Files and Settings keep it running; the PC page then offers the way back.

## Where the app differs from the drawings, and why

| Drawing | App | Reason |
|---|---|---|
| Toolbar 72 high | 88 high | A 56 button and its label do not fit into 72; the label ran over the edge |
| Keyboard covers the lower half of a full-width desktop | The desktop shrinks above it | Otherwise the text being typed is often hidden |
| "Rotate" | "Turn with the tablet" | It follows the tablet; it does not turn the picture by itself |
| No way to open the toolbar shown | Grip at the right edge | At the bottom it would cover the Windows taskbar |
| Connection shows four facts only | "Show details" opens the full measurements | They are needed to find faults, but not every day |
| Not drawn | Zoom and Touch menus, folder browsing, portrait trackpad, address box | Same parts as the drawn screens |
