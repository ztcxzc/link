# Setup, update and phone screens: design specification (0.4.0)

Read from the exported Stitch code and measured in the rendered screens. Windows sizes are effective pixels,
Android sizes are dp. Colours are the tokens of [spec-windows.md](spec-windows.md) and
[spec-android.md](spec-android.md); no new colour is needed except the dimming on phone screen 09.
Anything under "Not drawn" was written by hand and has no Stitch screen behind it.

# Windows: setup and update

Files: [setup/](setup/). Window 920x640, `window-bg`, 1 px `hairline` border. Positions below count from
inside that border.

## Type used here

| Use | Font, size / line height | Weight |
|---|---|---|
| Step title | Barlow 34 / 42 | 600 |
| Dialog title | Barlow 22 / 28 (page-title) | 600 |
| Text, checklist | Barlow 17 / 26 | 400 |
| Main button, "Later" on step 3 | Barlow 17 / 22 | 600 |
| Small lines | Barlow 14 / 22 | 400 |
| Step names, window title | Barlow 14 / 20 | 500 |
| Dialog buttons | Barlow 14 / 20 | 600 |
| Pairing code | IBM Plex Mono 96 / 104 | 500 |

## Frame shared by steps 01 to 05

| Part | Measurement |
|---|---|
| Title bar | 36 high, `panel-surface`, 1 px `hairline` below, "LAN Remote" 16 from the left |
| Minimise, close | 44x36 each, 10 px icons in `text-secondary`; `raised-surface` and `text-primary` under the pointer |
| Side margin | 64 |
| Step indicator | y 76, three columns 120 wide, 32 apart; line 2 high, name 8 below it (y 86) |
| Step colours | Done and current: `accent` line, `text-primary` name. Later: `hairline` line, `text-secondary` name |
| Title | y 162 |
| Main button | 180x44 (wider if the word needs it, 24 side padding), radius 3, `accent` with `on-accent` text; right edge on the margin, y 554, 40 above the bottom |

## Screens

| # | Screen | Content and position |
|---|---|---|
| 01 | Install | Sentence at y 220, `text-secondary`, at most 560 wide. Two small lines `text-secondary` at y 550 and 576: "Only devices on your home network can connect." and "Version 0.4.0, 3 MB". Button "Install" |
| 02 | Installing | Title "Installing". Three rows 48 high, centred in the space below the title (y 329, 377, 425). Icon 16 at x 64, text at x 96. No button |
| 03 | Get the app | White box 280x280, radius 3, at x 64, y 239. Three lines from x 392 (48 beside the box), centred on it: y 308, 366, 424. Number in `text-secondary`, text 16 after it in `text-primary`. Button "I have it" |
| 04 | Type the code | Two groups of three digits, 40 between the groups, centred in the window, y 306. Sentence 16 below, centred, `text-secondary`. Bottom left: spinner 16, then "Waiting for your Android" 12 after it, 14 / 22 `text-secondary`. Bottom right: "Later", text only, 44 high, 16 side padding, `text-secondary` |
| 05 | Done | Title "You are ready". Tick 16 at y 229, text 10 after it at y 224: "Pixel 9 is connected." in `text-primary`, "From now on, just open the app." in `text-secondary`. Button "Finish" |
| 06 | Update available | Dialog 480x300, `panel-surface`, 1 px `hairline`, radius 3, padding 32. Title, 16 below it up to three lines 14 / 22 `text-secondary`. Buttons 36 high, 16 side padding, 12 apart, bottom right: "Later" (`hairline` border, `text-primary`), "Update now" (`accent`) |

Tick: `M3 8.5L6.5 12L13 4.5` in a 16 box, line 1.75, round ends, `status-ok`. Spinner: circle radius 6, line
1.5, `accent` at 25 %, with a quarter of it in full `accent`; one turn in 1200 ms.

## Behaviour

- 01 to 02 on "Install", after the Windows prompt. If the prompt is refused, stay on 01.
- 02: a row shows the spinner and `text-secondary` while it runs, then the tick and `text-primary`. The third
  row reads "Looking for the video encoder" and becomes "Video encoder found: <name>". Then 03 opens by itself.
- 03: the box holds a real QR code for the newest Android app. Use the largest whole number of pixels per
  module that leaves at least 4 modules of white around it (a 37-module code: 6 px each, 222 wide).
- 04: opens a pairing code by itself and shows this PC's real name. When a device has paired, 05 opens by itself.
  "Later" closes setup; the PC app can show a new code at any time.
- 05: names the device that has just paired.
- 06: up to three short lines from the release notes. "Later" closes it.
- State change 80 ms linear and dialog 120 ms ease-out, as in the existing app.

## Not drawn

- A failed row on 02: a 16 px cross in `fault`, the text in `text-primary`, one line 14 / 22 `text-secondary`
  under it saying what to do, and the main button "Try again".
- Update running: the same dialog, title "Updating", a 2 px `accent` line on `hairline` across the 414 px of
  content in place of the three lines, no buttons. If it fails: one line in `text-secondary`, buttons "Later"
  and "Try again".

# Android: phone

Files: [phone/](phone/). Drawn at 390x850 upright and 850x390 on its side. Heights count from below Android's
status bar (44 in the pictures), which Android draws itself.

## Type on phones

| Token | Size / line height | Weight |
|---|---|---|
| screen-title | 28 / 34, spacing -0.3 | 600 |
| panel-title, digits, number keys | 20 / 26, spacing -0.2 | 600 |
| body | 16 / 24 | 400 |
| button, PC name in a list | 16 / 24 | 500 |
| small, choices, tabs on its side | 14 / 20 | 500 |
| tab label upright | 13 / 18 | 500 |

## Parts on phones

| Part | Specification |
|---|---|
| Page margin | 20 |
| Main button | 52 high, corner 12, `primary` with `on-primary` text |
| Quiet button | 52 high, text only, small, `on-surface-muted` |
| Switch | 48x28, knob 20, 4 from the edge. On: `primary`, knob `on-primary`. Off: `surface-elevated`, knob `on-surface-muted`. The whole row reacts |
| Back arrow | Icon 24 in a 48 target; target at x 8, icon at x 20 |
| Bottom tabs (upright) | 72 high, `surface`, four equal parts; icon 24 at 13 from the top, label 4 below. Active `primary`, others `on-surface-muted` |
| Top bar (on its side) | 48 high. "LAN Remote" 16 / 24 500 at the left, text tabs at the right, 24 apart |
| Choice | 48 high, `surface-raised`, corner 12; parts 40 high, 4 inside and 4 apart; selected part `pressed` with `on-surface`, others `on-surface-muted` |
| Icons | 24, line 1.75, round ends, as in the tablet app |

## Screens

| # | Screen | Content and position |
|---|---|---|
| 01 | PC, upright | 16 below the status bar: picture 350 wide, 16:10, corner 16. 24 below: dot 10 in `success`, 8 beside it "On, same network" (small, muted). 8: PC name (screen-title). 24: button "Open desktop", full width. 24: row 56 high "Connect automatically" with switch. Bottom tabs |
| 02 | PC, on its side | Top bar. Left column 300 wide, 32 gap, picture in the rest (478x296, corner 16). Both centred in the 342 below the bar. Column: status 20, 4, name 34, 16, button 52, 16, row 48 |
| 03 | First start | 24 below the status bar: "Choose your PC". 8: sentence (body, muted). 32: rows 72 high, 12 apart, `surface-raised`, corner 16, 20 side padding, monitor icon, name 16 beside it. "My PC is not here": quiet, centred, 32 above the bottom. No tabs |
| 04 | Code, upright | Back arrow 8 below the status bar, 8, "Type the code", 8, sentence. 32: six boxes 48x60, corner 12, `surface-raised`, spread over the full width (12.4 apart at 390 wide). Number pad: round keys 72, 16 apart, 248 wide, centred, 32 above the bottom |
| 05 | Code, on its side | Two equal columns, 32 apart, both centred in the height. Left: back arrow, 4, title, 4, sentence, 24, boxes 8 apart. Right: round keys 64, 12 apart, 216x292 |
| 06 | Settings list | 16 below the status bar: "Settings". 24: five rows 64 high, 8 apart; name (body), summary (small, muted), chevron 24 at the right in `on-surface-muted`. Bottom tabs |
| 07 | Settings section | Back arrow 8 below the status bar, title beside it at x 64. 24: name (body), 12, choice. 24 between groups. Switch rows 56 high, 24 apart. Bottom tabs |
| 08 | Toolbar over the desktop, on its side | 428x64, `surface-raised`, corner 16, centred, 12 above the bottom. Eight round buttons 48, 4 apart, 8 inside, `surface-elevated`. Touch, Keyboard, Zoom, Quality, Clipboard, Files, More, Leave (icon in `danger`). No labels |
| 09 | Update available | Page dimmed with black at 60 %. Sheet at the bottom, `surface-raised`, top corners 16, 20 side padding: 24, title (panel-title), 12, two lines (body, muted), 24, "Update now" full width, 8, "Later" quiet, 32 |

Code boxes: the next empty one has a 2 dp `primary` border. Number keys are `surface-raised`, `pressed` while
touched. The delete key has no fill, and the place left of 0 stays empty.

## Tablet: Settings with the way back (phone/10)

Take **only the button** from this picture; the rest of the page stays as it is in the app.

| Part | Specification |
|---|---|
| Place | Top bar (72 high), 24 right of "LAN Remote", centred in the height |
| Button | 48 high, corner 12, `primary` with `on-primary`; 16 side padding, monitor icon 24, 8, "Back to desktop" |
| Type | The tablet's button token, 17 / 22 600 (drawn as 16 / 24 500) |

## Behaviour

- **Back to desktop** appears only when the page was opened from the desktop's own toolbar and that session is
  still running. It stays while the person moves between tabs, and goes when the desktop opens again or the
  session ends. After starting the app and going straight to Settings it is never there. Android's Back does
  the same as the button while it is shown.
- First start: tapping a PC opens the code page. "My PC is not here" opens the existing address box.
- Code: the sixth digit sends the code; there is no confirm button. A wrong code empties the boxes and says so
  in place of the sentence.
- Settings on a phone: the list opens a section; the arrow and Android's Back return to the list.
- Update: "Later" or a tap beside the sheet closes it. Never show it over a running desktop.
- State change 120 ms ease-out, sheet and toolbar 200 ms cubic-bezier(0.2, 0, 0, 1), as on the tablet.

## Not drawn

- **Back to desktop on a phone.** Upright: the same button, full width, 52 high, 8 above the bottom tabs.
  On its side: 40 high in the top bar, 16 right of "LAN Remote".
- **Toolbar on an upright phone.** The row of eight is 428 wide and does not fit 390. Use two rows of four with
  the same buttons: 220x116, corner 16, 12 above the bottom.
- **Narrow phones (360 wide).** The code boxes move to 6.4 apart; everything else fits.
- **Low phones on their side (about 330 usable).** The number pad needs 292 and still fits; the picture shrinks.
- **Update on its side.** The same sheet, 420 wide, centred, at the bottom.
- **Tablet update.** The same content as a centred panel 480 wide, corner 16, 32 padding, tablet type.
- **Files and Connection on a phone.** Not part of this set. Use the parts above in one column.

# What to ignore in the exported code

- Stitch forces 1024 or 884 px minimum page heights. They are removed from these files.
- The near-black area around the Windows update dialog is Stitch's canvas, not part of the design.
- Half-transparent or lighter colours under the mouse on Android, and fading main buttons. Use `pressed`.
- State changes of 100 ms on Windows. Use 80 ms linear.
- The QR code is only a drawing and cannot be scanned.
- "9:41", the Wi-Fi and the battery signs belong to Android.
- The summaries on 06 are samples ("Version 0.3.2", "Trackpad mode, tap to click", "Code required on new
  devices"). Build them from the real settings, such as "Balanced, 120 per second".
- 07 shows four of the Picture settings. Keep all the settings the app has, in the same style.
- The selected part of a choice is drawn with corner 12 inside corner 12. Use 8.
- The tablet picture uses margin 24, body 16 / 24, 48x28 switches, and a highlighted name in `primary`. The
  app's own 48, 17 / 26, 56x32 and `on-surface` stay.
- The desktop picture is the project's own drawing; Stitch's wallpaper image was replaced.
