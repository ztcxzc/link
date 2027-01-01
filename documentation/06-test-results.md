# Test results

**In short:** 120 pictures per second at 2560x1600 with about 40 ms of delay, on one PC with AMD graphics and one tablet. Every
section says which version it was measured with. What has not been tested is listed at the end.

31 December 2026, on the real devices: ROG Ally (wired, 2560x1440 at 120 Hz) and HONOR Pad 9 (5 GHz
Wi-Fi 5, 433 Mbps link, 60 Hz panel). HEVC, 1440p, 60 fps, Balanced profile unless noted. Measured with
version 0.1.0 unless noted.

## How delay is measured

The PC stamps each picture when Windows presents it, and both clocks are matched over the network.
Capture, encoding, network and decoding are measured. The last step, from decoded to visible, uses the
time Android expects the picture to appear. So the total is **measured up to the display and predicted
from there**. It has not been checked with a camera yet, and does not include touch input.

## Delay

| Content | Median total | Notes |
|---|---|---|
| Ordinary desktop use | 43 to 48 ms | Read from the overlay in many sessions |
| Animated window, 60 fps | 44 to 46 ms | It was 46 to 51 ms before frames were timed to the tablet's display |
| 1080p desktop | 37 ms | One reading |
| Full-screen motion, 47 Mbps | 54.7 ms (95 %: 58.5) | 41 seconds. Larger pictures take longer to send |
| Animated window during a 120 Mbps file transfer | 51 to 53 ms | Still 60 fps, no loss |

Typical stages for the desktop: capture 0 to 4 ms, encoding 3.2, network 1 to 5, decoding 11 to 12,
display 20 to 26. The display step is the largest and depends on the 60 Hz panel.

Gaming Mode has [its own report](08-gaming-mode.md).

## Under load, version 0.4.0

The program `windows-host/examples/stress.rs` runs a real session on one PC, from recording to the repaired picture, and
makes the network between the two ends as bad as wanted. Decoding and a real Wi-Fi are not part of it. Encoding was AMD's,
the picture a scrolling mix of small text and photos, five seconds for each line, one after the other in one session.

1280x800 at 60 per second, up to 60 Mbps:

| Network | Pictures per second | Longest gap | Lost pictures | Quality allowed |
|---|---|---|---|---|
| Perfect | 60 | 20 ms | 0 | 60 Mbps |
| 0.3 % lost, up to 3 ms late | 60 | 44 ms | 0 | 60 Mbps |
| 2 % lost in groups of 5, up to 15 ms late | 60 | 49 ms | 0 | 60 Mbps |
| 5 % lost in groups of 8, up to 25 ms late, 40 Mbps | 58 | 139 ms | 2 | 60 Mbps |
| 15 % lost in groups of 4, up to 10 ms late | 58 | 102 ms | 4 | 9 Mbps |
| Every packet twice and out of order | 60 | 29 ms | 0 | 24 Mbps, still rising |
| 20 Mbps | 60 | 29 ms | 0 | 60 Mbps, of which 7 were needed |
| 8 Mbps, up to 30 ms late | 55 | 318 ms | 3 | 2 Mbps |
| Nothing at all for 0.2, 1 and 4 s | Picture back after at most 0.15 s, without a new connection | | | |

Version 0.3.0 showed no picture at all at 8 Mbps, because it gave up each one that took longer than 40 ms. It also fell to
5 Mbps when packets were only late or doubled. Both are fixed.

| Load during a session | Result |
|---|---|
| 45 sessions one after the other | None failed, at most 0.29 s to the first picture. Memory and handles did not grow |
| 20,319 connections with garbage from 8 threads, in 6 s | 60 pictures per second, none lost; a paired device still got in |
| 417,040 garbage packets at the video and input ports, in 5 s | 60 pictures per second, none lost |
| 30 changes of size, format and speed in 3.6 s | The session went on |
| A 500 MB file at the same time | 60 pictures per second; touch answered within 2 ms; the file's checksum was right |
| Streaming process killed | Noticed after 21 ms, picture back after 0.19 s |

2560x1600 at 120 per second, up to 60 Mbps, version 0.4.1:

| Network | Pictures per second | Longest gap | Lost pictures |
|---|---|---|---|
| Perfect, usual home Wi-Fi, busy Wi-Fi | 120 | 10, 24, 37 ms | 0 |
| 5 % lost in groups of 8, up to 25 ms late, 40 Mbps | 49 | 766 ms | 26 |
| 5 % lost, one at a time | 120 | 22 ms | 0 |
| 15 % lost in groups of 4 | 119 | 64 ms | 2 |
| Every packet twice and out of order | 120 | 14 ms | 0 |
| 20 Mbps | 101 | 890 ms | 14 |
| 8 Mbps, up to 30 ms late | 31 | 640 ms | 4 |
| Nothing at all for 0.2, 1 and 4 s | Picture back after 0.15, 1.1 and 0.26 s | | |

The other load was repeated at this size: 45 sessions, 20,334 connections and 420,238 packets with garbage, 30 changes and a
500 MB file. It stayed at 120 pictures per second with none lost, and a killed streaming process was replaced within 0.22 s.

## On the tablet, version 0.4

Measured on the HONOR Pad 9 with the PC app installed by its own setup window:

- Full-screen motion at 2560x1600: 114 pictures per second shown, 99 % of the gaps at most 16.7 ms, the longest 17 ms.
  Version 0.4.0 had asked for only 60, because this tablet's decoder promises less than it does. 0.4.1 asks for more than
  the promise and steps back once a device cannot keep up.
- A Windows permission prompt appeared on the tablet, and No, tapped there, refused it. The session went on.
- Ctrl+Alt+Del showed Windows' own page, and Cancel, tapped there, closed it.
- Settings from the quick menu showed Back to desktop, which returned to the running desktop.
- While waiting the PC app uses 3.2 MB.

## Kinds of devices, version 0.4.0

| Checked on | What |
|---|---|
| Emulated phone, Android 9 | First start, address, code, connecting by itself, picture, bar, menu, keyboard, settings, Back to desktop |
| Emulated phone, Android 16 | First start, address, code, picture, a change of the PC's screen during the session |
| Emulated tablet, Android 12 | The same, and the settings with Back to desktop |
| Ways to encode, all on one AMD chip | AMD's own interface 3.8 ms, Windows HEVC 4.5 to 4.8, Windows H.264 6.3 to 6.5, processor 5.3 (all at 1920x1200) |

## Compared with RustDesk

Same PC, tablet, network and full-screen 60 fps test video. Counted are the pictures the tablet really
showed, from Android's display service, and checked with a screen recording. Each run counted
28 seconds, after 8 seconds of the video to settle.

| | LAN Remote | RustDesk 1.4.9, as set up | RustDesk, set to 60 fps and best quality |
|---|---|---|---|
| Pictures shown per second | **46.9 and 49.0** (two runs) | 11.0 | 11.0 |
| The same from the recording | 44.0 | 10.1 | 9.8 |
| Median time between pictures | 16.7 ms | 100 ms | not noted |
| Longest | 66.7 ms | 133 ms | not noted |
| Processor on the PC, share of one core | 10 % | 10 % | 12 % |
| Private memory on the PC | about 83 MB | 467 MB | 467 MB |

- Another animated page was running on the PC in every run, which costs all of them some pictures.
- LAN Remote's memory is the stream worker (68 MB), the background program (3 MB) and its open window (12 MB).
- Delay is not compared. RustDesk shows only the network's share of it, not the way from screen to screen.
- RustDesk's own display claimed 30 and 26 pictures per second.
- One video on one PC. RustDesk may do better on other hardware.
- The table is from version 0.1.0. Version 0.2.0, with the PC at 1920x1200, showed 50.2 and 47.5 pictures per
  second in two runs, at 9 and 13 % of one core and 60 MB (72 MB with its window open).

## 120 pictures per second, sharpness and losses, version 0.3.0

2560x1600, HEVC, Balanced (up to 80 Mbps), tablet panel at 120 Hz. The test picture is drawn by the
graphics chip at a true 120 per second. "Before" is the 0.2.0 tablet app at 60 fps with a processor-drawn
60 fps video, and the PC program already at 2560x1600 unless noted. So the columns differ in more than the version.

| Full-screen motion | Before | 0.3.0 |
|---|---|---|
| Pictures arriving per second | 57 | 120 |
| Pictures the tablet really showed per second | 47 to 50 (at 1920x1200) | 112, while the PC drew 114 |
| Median total delay | 55 to 56 ms | 39 to 43 ms |
| Edge contrast kept on the tablet | 78 % (at 1920x1200) | 100 % |

**Five minutes of full-screen motion:** 116 to 120 pictures per second in every half minute, 3 of about 36,000
dropped, 0.03 to 0.16 % of packets lost and repaired, delay 39 to 43 ms. The battery stayed at 30 °C, Android
reported no heat, and the PC's memory did not grow (94 MB for all three processes with the window open).

**Ways of sending**, alternating every 10 seconds within one session, about 16 seconds each:

| | 50 Mbps: lost, delay | 100 Mbps: lost, delay |
|---|---|---|
| As before | 0.003 %, 43.7 ms | 0.52 %, 51.6 ms |
| Spread out in time | 0.049 %, 43.5 ms | 0.28 %, 46.1 ms, but only 66 pictures per second |
| Marked as live video (used) | 0 %, 38.3 ms | 0.16 %, 41.7 ms |

- Scrolling small text at 80 Mbps lost 0.23 to 0.25 %, more than other motion. One or two pictures were dropped in 20 to 26 seconds.
- "Sharp" (up to 120 Mbps) showed 105 to 111 pictures per second and lost 0.37 to 0.51 %.
- Earlier versions also counted late packets as lost, so their loss figures are too high.
- What was wrong with the picture: 1920x1200 was enlarged on the tablet, coloured text smoothing does not survive
  video, dark greys were slightly green, and after a quiet moment the bitrate fell from 50 to 5 Mbps in motion.
- Colours of flat areas now differ by at most one step of 255 in almost all pixels.
- The desktop size, the saved size and the text smoothing all returned after leaving, and after the PC program
  was killed during a session. The size was added to the driver by itself, in 0.7 s from tap to fitted desktop.

## The PC's display fitted to the tablet, version 0.2.0

| | Result |
|---|---|
| Tablet connects | 2560x1440 becomes 1920x1200 within about 0.4 s; the desktop fills the tablet without bars |
| Tablet leaves | Back to 2560x1440 |
| PC program killed during a session | The old size returned as soon as it started again, and the tablet reconnected |
| Delay with 1920x1200 | 46 to 48 ms (two readings) |

The monitor offers no sharper size of the tablet's shape. Its own 2560x1440 shows more detail, but with black
bars on the tablet.

## Connecting by itself, version 0.2.0

| | Result |
|---|---|
| App opened, PC on | The desktop opens without a tap, after about 0.5 to 2 s |
| App opened first, PC program started later | Connected 1.3 s after the PC program started |
| PC program restarted during a session | Picture back by itself |
| Left with the Leave button | Stays on the PC page until opened again |
| "Open this window" switched on | The PC app's window opens in front of the others when the tablet connects |

## Five minutes of full-screen motion

| | Result |
|---|---|
| Packets lost | 0.17 % on average, repaired by error correction or resending |
| Encoding | 3.7 ms median, 4.0 ms at most |
| Tablet | 30 to 31 °C, no thermal throttling; charged from 15 to 18 % meanwhile |
| Stream worker | 66 to 67 MB of private memory throughout, about 12 % of one processor core |
| Background program | 3.1 MB of private memory |

This run also showed pictures being sent at 73 instead of 60 per second. That is fixed; the 41 second
run in the table above was made afterwards, at 57 pictures per second.

## Memory on the PC

| State | Private memory |
|---|---|
| Waiting for a connection | about 3 MB, of which 1.4 to 2.2 MB are really in use (version 0.2.0) |
| Session running | about 66 MB more. Nearly all of it is AMD's graphics driver and encoder |

## Network test in the app

500 packets in 10 seconds during a session: 6.0 ms average round trip, 1.8 minimum, 45.2 maximum,
1.4 ms jitter, none lost, 291 Mbps.

Version 0.2.0, without a session, 30 seconds with a packet every 200 ms: 6.5 ms average round trip, none lost,
293 Mbps.

## Checked on the real devices

| Area | Result |
|---|---|
| Direct touch: tap, double tap, drag, long press, two-finger tap and scroll, three-finger tap, pinch | Works |
| Trackpad and Pointer modes | Work |
| Mouse and keyboard, simulated as connected devices | Work |
| On-screen keyboard: letters, capitals, symbols, arrows, Ctrl combinations | Works |
| Clipboard both ways, with Arabic text and an emoji | Works |
| Files both ways: 419 MB file, nested folder, empty file, Arabic name | Works, SHA-256 equal |
| Pause, resume and cancel a transfer | Works |
| Portrait and landscape | Work |
| Resolution change on the PC during a session | Continues by itself |
| Stream worker killed | Picture back in about 1.5 s; the file transfer continued |
| PC program killed and started again | Reconnected within about 3 s |
| Ending a session from either side | Works |
| Installing: files, start with Windows, firewall rule; pairing kept | Works |
| Updating the installed 0.1.0 to 0.2.0; pairing and settings kept, tablet connects by itself | Works |
| Pairing with a code; key fingerprint equal on both sides | Works |
| Wrong pairing code | Refused, with two tries left, and noted in the PC's security log |

The redesigned tablet screens of version 0.2.0 were checked again: touch, connected and on-screen keyboard,
clipboard, files with pause and resume, pairing, network test, all settings pages and portrait.

## Faults found and fixed in this round

- The app crashed when the desktop was left while the session stayed open.
- HONOR's own three-finger swipe caused a stray drag on the PC.
- The PC waited for a tablet whose session had been ended on the PC itself.
- Silent connections from another device could have kept a paired tablet out.
- Sharpening pictures took bandwidth from new ones during motion.

In version 0.2.0:

- **Security:** a tablet that had forgotten the PC could connect again without a code, as long as the PC still
  knew the tablet. It then trusted whatever PC answered. Now it always needs the code.
- The PC window opened behind the others when a tablet connected.
- The tablet read the clipboard on every connection, which HONOR announces each time. Now only when it is new.

## Not tested yet

- Lending USB devices: no physical device and not the driver in Windows. What was tried instead is in [USB](10-usb.md#what-was-tried)
- Gaming Mode on the tablet and with a real game
- Graphics chips from Intel, NVIDIA and Qualcomm, and Android devices other than the HONOR Pad 9, apart from emulated ones
- Uninstalling, including the removal of the added screen size; signing in on the lock screen
- The tablet's own touch keyboard: Android hides it while the keyboard cover is attached
- Sessions longer than seven minutes
- Sleep and wake of the PC, a restart of the router, a real loss of Wi-Fi, weak signal, 2.4 GHz, and a
  PC on Wi-Fi
- The question before every connection, on the tablet (covered by automated tests only)
- The total delay with a camera, and the delay from touch to picture
