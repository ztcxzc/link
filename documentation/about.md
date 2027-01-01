# Everything about LAN Remote

Version 0.6.0. This page describes the whole project: what it does, how it looks, how it is built and why. It is
also the starting point for clients on other systems.

**Contents:** [Idea](#the-idea) · [First start](#first-start) · [Features](#features) · [Look](#look) ·
[How it works](#how-it-works) · [Bad networks](#when-the-network-is-bad) · [Security](#security-and-privacy) ·
[Updates](#updates) · [Numbers](#numbers) · [Limits](#limits) · [Protocol](#protocol) · [The code](#the-code)

## The idea

LAN Remote shows a Windows PC on an Android tablet or phone in the same network and lets you control it as if
you sat in front of it. It does this one thing and is built around it:

- **One network.** Without the detours that remote programs for the internet need, a picture takes about 40 ms from
  screen to screen.
- **No middleman.** There is no account and no server. The devices know each other by their keys.
- **Nothing to learn.** Install, type six digits once, done. After that, opening the app opens the desktop.
- **No burden on the PC.** While nobody is connected, a program of about 3 MB waits. Everything heavy is loaded for a
  session and leaves with it.

There is no sound, on purpose: it was not wanted for the first version.

## First start

| Step | On the PC | On the tablet or phone |
|---|---|---|
| 1 | Open `LAN-Remote-Setup.exe`, press Install, and Yes when Windows asks | |
| 2 | Shows a QR code that leads to the app | Scan it and install the app |
| 3 | Shows six digits as soon as the app finds the PC | Type them |
| 4 | "Ready" | The desktop is open |

That single Yes covers everything: the program's place in Program Files, the start with Windows, the
firewall rule for the local network, and access to permission prompts and the lock screen.

If the video of this PC's graphics chip cannot be used, step 1 finds that out and says so.

## Features

### Seeing

- Picture in the exact size of the tablet's screen, up to 2560x1600, at 60 or 120 per second.
- The PC's screen takes the tablet's shape during a session and gets its own back afterwards, even after a crash or
  power cut. If Windows does not offer the size, LAN Remote adds it to the driver on AMD chips. Elsewhere it takes the best size there is.
- Text gets grey instead of coloured edges meanwhile, because video would smear coloured ones.
- Still pictures sharpen within a fraction of a second.
- HEVC or H.264, chosen by what the device decodes in hardware. Games can also use AV1.
- **Gaming Mode:** while a game is in front on the PC, a second way of streaming takes over, made for little delay and quick repairs. It
  has settings of its own, and both devices show when it is on. Afterwards everything is as before. See [Gaming Mode](08-gaming-mode.md).
- Three qualities, Fast, Balanced and Sharp, or your own mix.
- Zoom with two fingers, or one dot of the PC on one dot of the tablet.
- Live numbers in a corner, if you want them.
- Held upright, the lower half of the screen becomes a trackpad.

### Controlling

| Fingers | Touch | Trackpad | Pointer |
|---|---|---|---|
| Tap | Click there | Click | Click |
| Tap twice | Double click | Double click | Double click |
| Tap with two / three | Right / middle click | Right / middle click | Right / middle click |
| Drag | Drag on the PC | Move the pointer | The pointer follows |
| Hold | Right click | Hold the button | Hold the button |
| Tap twice and drag | | Drag on the PC | Drag on the PC |
| Drag with two | Scroll | Scroll | Scroll |
| Pinch | Zoom | Zoom | Zoom |

- Android's own keyboard, with a row for Esc, Tab, Ctrl, Alt, Win, Del, the arrows and F1 to F12.
- Keyboards, mice and pens connected to the tablet.
- Alt+Tab, the Windows key and other shortcuts of a connected keyboard go to the PC instead of Android, once *Keyboard shortcuts go to
  the PC* is switched on under Settings, Touch. Only while the desktop is in front; in other apps the keyboard works as usual.
- Up to four game controllers connected to the tablet. Games on the PC see them as Xbox 360 controllers, with all buttons, sticks
  and triggers. Windows only allows that with a driver: the PC needs the free
  [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases), which is not part of LAN Remote. Without it, everything else works.
- Permission prompts, the lock screen and Ctrl+Alt+Del.
- Clicks and keys arrive exactly once and in order, also when packets get lost. If the connection breaks, everything
  that was held down is let go.

### The bar

The grip at the right edge, or Android's Back, opens it:

| Button | Does |
|---|---|
| Hand | Touch, Trackpad or Pointer |
| Keyboard | Opens and closes the keyboard |
| Magnifier | Fit, actual size, or free zoom |
| Sliders | Quality |
| Clipboard | Sends or fetches copied text |
| Folder | Files |
| Dots | Shortcuts such as Alt+Tab and Start, Ctrl+Alt+Del, trackpad mode, turning, live numbers, Gaming Mode, settings |
| Red door | Leaves the desktop |

Pages opened from here have a **Back to desktop** button, because the session goes on meanwhile. It is not there if you
opened the app and went straight to the page.

### Files and clipboard

- Files and whole folders, both ways, with pause, resume and cancel. Each file is compared by its SHA-256 sum.
- On the PC, drop files on the window. On Android, choose them on the Files page.
- Copied text is shared both ways, if switched on.
- File transfers have their own connection and take only the bandwidth the picture leaves.

### USB devices

**New, and not tried with a real device yet.** What is plugged into the tablet can be used by the PC as if it were plugged in there: Windows
gets the device itself, not a copy of its files. On the tablet: USB, *Use on the PC*. The PC asks its owner the first time. Windows only
allows that with a driver: the PC needs the free [usbip-win2](https://github.com/vadimgrn/usbip-win2/releases), which is not part of LAN Remote.
Android keeps ordinary keyboards and mice to itself; those control the PC anyway. How it works, what protects it and what has been
tried: [USB devices of the tablet, on the PC](10-usb.md).

### Connecting

- The app opens the PC it knows by itself. Leave stops that until the app is opened again.
- After an interruption it reconnects by itself, also after the PC slept or restarted.
- Several PCs and several devices can be paired. One device at a time sees a PC.
- If the PC is not found, its address can be typed.

### The PC app

It has these pages: Dashboard, Connection, Network, Streaming, Encoder, Performance, Devices, USB, Security, File transfer,
Diagnostics and Settings. For daily use none of them is needed. They show who is connected, end a session, let devices only watch,
measure the network, compare encoders, and write a report for finding faults. While someone is connected, the icon in the notification area changes.
The licenses of LAN Remote and of everything in it can be read under Settings, Open source licenses.

### All settings of the Android app

| Page | Setting | At first |
|---|---|---|
| General | Connect automatically | on |
| | Keep the screen on | on |
| | Use the full screen | on |
| | Share the clipboard | on |
| | Look for updates | on |
| | Show the last picture | on |
| Picture | Quality: Fast, Balanced, Sharp | Balanced |
| | Size: Fit, Actual size, Free | Fit |
| | Turn with the device | off |
| | Show live numbers | off |
| | Largest picture | The screen's own |
| | Pictures per second | The most the screen shows |
| | Video format: HEVC, H.264 | HEVC, if the device has it |
| | Most data: 35, 50, 80, 120 Mbit per second | 80 |
| | Cool down when hot | on |
| Gaming | Gaming Mode: Automatic, Always, Off | Automatic |
| | Quality: Fast, Balanced, Sharp | Balanced |
| | Largest picture | The screen's own |
| | Pictures per second | The most the screen shows, up to 120 |
| | Most data: 60, 100, 150, 250 Mbit per second | 150 |
| | Video format: Best, HEVC, AV1, H.264 | Best |
| | Skip late pictures: 8, 16, 33 ms | 16 ms |
| Touch | Your finger: Touch, Trackpad, Pointer | Touch |
| | Pointer speed, scrolling direction | Normal, natural |
| USB | Connect known devices by themselves | off |
| Safety | Ask for the screen lock | off |
| | Your PCs: add, remove | |
| | Show security keys | off |
| About | Version, updates, device, decoder, open source licenses | |

### The settings of the PC app that matter most

| Page | Setting | At first |
|---|---|---|
| Settings | Fit this display to the device | on |
| | Open this window when a device connects | off |
| | Start with Windows, stay in the notification area | on |
| | Keep display and system awake during a session | on |
| | Look for updates | on |
| Security | New pairing code, lock screen access | access on after Setup |
| | Always ask before connecting | off |
| | End sessions after some hours | never |
| Devices | For each device: watch, control, clipboard, files | all allowed |
| Streaming | Let the device decide, or a fixed profile | the device decides |
| File transfer | Folder; bandwidth during a session | Downloads\LAN Remote; 120 Mbps |

## Look

Both apps are dark, flat and calm. The PC app is a precise tool with thin lines and small type. The Android app has
large type, few words and big targets, because it is used with fingers and from further away. Neither has
gradients, glass effects or decoration; only the icon's tile is shaded a little. One blue marks what can be done next or is active, and nothing else.

![The PC app's dashboard, with sample data](pictures/pc-dashboard.png)

### Colours of the PC app

| Name | Value | Used for |
|---|---|---|
| Window | `#141617` | Background |
| Surface | `#1B1E20` | Panels, title bar, side bar |
| Raised | `#24282B` | Buttons, fields, what is under the pointer |
| Line | `#30353A` | Borders and separators, always 1 pixel |
| Text | `#E6E8E9` | Text |
| Muted | `#9BA3A9` | Explanations and labels |
| Off | `#5F676D` | What is not available |
| Accent | `#7DB3D9` | Main button, active page, curves |
| OK | `#6FB58A` | Works, connected |
| Caution | `#D9A94E` | Needs attention |
| Fault | `#D9675F` | Failed; ending a session |

![The Android app on a phone: first start, and the settings during a session](pictures/phone.png)

### Colours of the Android app

| Name | Value | Used for |
|---|---|---|
| Background | `#0E0F11` | Every page |
| Raised | `#1A1C20` | Panels, code boxes, the bar over the desktop |
| High | `#24272C` | Round buttons, keys, notices |
| Pressed | `#32363D` | While a finger is on it |
| Text | `#F4F5F6` | Text |
| Muted | `#A3A8B0` | Explanations |
| Disabled | `#6A7079` | What is not available |
| Accent | `#5EB1FF` | Main button, active page, switches |
| On accent | `#0E0F11` | Text on the accent colour |
| OK | `#5BD08B` | The PC is there |
| Bad | `#FF6B61` | Leave, remove, failures |
| Veil | `#000000`, 70 % | Over the desktop while something else is open |

### Type

| App | Font | Sizes in use (size / line height) |
|---|---|---|
| PC | Barlow | 34/42 setup title, 22/28 page title, 17/26 setup text, 15/20 section, 14/20 text, 14/22 explanations, 12/16 captions |
| PC, numbers | IBM Plex Mono | 96/104 pairing code, 28/32 and 18/24 readings, 14/20 and 12/16 values, 11/14 axes |
| Android tablet | Schibsted Grotesk | 40/48 title, 32/40 fact, 22/28 panel, 17/26 text, 17/22 button, 14/20 small |
| Android phone | Schibsted Grotesk | 28/34 title, 20/26 panel, 16/24 text and button, 14/20 small, 13/18 tabs |

### Shapes and movement

- PC: corners of 3 pixels, a grid of 4 pixels, no shadows. Setup is a window of 920 x 640.
- Android: corners of 12 dp, panels 16 dp, round buttons. Touch targets are at least 48 dp. Side margins are 48 dp on tablets
  and 20 dp on phones.
- Movements are short (about 0.2 s), start fast and end softly: `cubic-bezier(0.2, 0, 0, 1)`.
- The icon is a screen and a phone, joined by a line with two dots. In the PC's notification area it gets a green dot during a session.
  `tools/make_icons.py` draws it for every platform; [brand](brand) has it as files.

The interfaces were first designed in Google Stitch and then built after measured specifications:
[PC](design/spec-windows.md), [Android](design/spec-android.md), [setup and phones](design/spec-setup-and-phone.md).

## How it works

```
 PC                                                        Tablet or phone
 desktop -> record -> convert -> encode -> split, encrypt  ==== UDP 52710 ====>  collect, repair -> decode -> screen
            (all of it on the graphics chip)
 pointer, keys <- apply <- decrypt                         <=== UDP 52711 =====  fingers, mouse, keyboard
 agent: pairing, settings, clipboard                       <=== TCP 52712 ====>  the same
 files                                                     <=== TCP 52712 ====>  files, a connection of their own
 USB driver                                                <=== TCP 52712 ====>  USB devices, a connection for each
```

**One picture, step by step**

1. Windows says that the desktop has changed (DXGI Desktop Duplication).
2. A small shader turns it into video colours (BT.709), right where it lies in graphics memory.
3. The graphics chip encodes it. The first way that works is used: AMD's own interface, the driver's encoder through
   Windows (AMD, Intel, NVIDIA, Qualcomm), the same with the other video format, and at last the processor
   with at most 1920x1200 at 30 pictures per second. You are told if that happens.
4. It is split into packets of 1360 bytes, some repair packets are added, and each is encrypted.
5. The device puts it together again, repairs what is missing, and hands it to its hardware decoder, which draws
   straight to the screen.
6. The device reports when its screen refreshes. The PC times the next picture so that it is ready just before that.

**The parts of the PC program.** It is one file with several roles, so that memory is only spent while a role is needed.

| Role | Runs | Memory |
|---|---|---|
| Agent | Always, in the notification area | about 3 MB |
| Streaming | During a session | about 76 MB, nearly all of it the graphics driver |
| Window | While it is open | about 12 MB |
| Setup | For seconds, while installing | |
| Helper service | For a moment, when a session starts or for Ctrl+Alt+Del | |

If streaming or the window crashes, the agent goes on and starts it again.

## When the network is bad

Wi-Fi loses packets and delays them. LAN Remote reacts in this order:

1. **Repair.** Extra packets (Reed-Solomon) replace lost ones at once. The more is lost, the more of them are sent: 3 to 30 %.
2. **Ask again.** What cannot be repaired is requested up to three times, after 3, 13 and 23 ms.
3. **Start anew.** If a picture has stopped arriving for 40 ms, a complete new one is requested.
4. **Send less, but only if that helps.** Delays and losses can come from too much data or from a neighbour's Wi-Fi.
   Each cut is an experiment. If things improve, the rate stays just below what got through. If not, the cut
   is taken back, so that quality is not given away for nothing.
5. **Fewer, clearer pictures.** Below about 10 Mbps the number per second is halved, below 4 Mbps halved again.

Touch and keys do not wait for any of this. They have their own path, and each packet repeats everything the PC has
not confirmed yet.

What that achieves was measured with a deliberately bad network. See [Numbers](#numbers).

## Security and privacy

- **Pairing:** the six digits are never sent. Both sides prove that they know them (SPAKE2), so that listening does not help, and
  guessing has to happen on the PC itself: three wrong tries and the code is gone. After that, only somebody at the PC can make a new one.
- **Afterwards** the devices know each other by permanent X25519 keys. Each connection is a Noise XX handshake with
  ChaCha20-Poly1305. A device or PC with another key is refused.
- **Video and input** are encrypted with AES-128-GCM, with new keys for each session and protection against replaying.
- **Local only:** the PC answers private addresses only, on one port. The firewall rule covers the local subnet.
- **Keys** are protected by Windows (DPAPI) and the Android Keystore.
- **Lock screen and permission prompts** are only visible to Windows itself. A small service starts the streaming part with
  the rights for that, for a moment per session. Whoever has a paired device can answer such prompts, as if sitting at the PC. The
  screen lock of the device can be asked for before each connection (Settings, Safety). The access can be switched off on the
  PC under Security.
- **Keyboard shortcuts** need one of Android's accessibility services, because no other kind of app gets to see Alt+Tab. It is off until
  you switch it on, in Android's own settings. It asks for keys only, not for what is on the screen, uses them only while the desktop
  is in front, and stores nothing.
- **USB devices:** the PC asks its owner before the first use of each, and again if a device comes back as another kind. Every message is
  checked before Windows' driver gets to see it. Both sides can end it at any moment. [More](10-usb.md#security)
- **Privacy:** there are no statistics, no accounts and no crash reports. The only contact with the internet is the question
  for a newer version, which GitHub answers. It contains nothing about you, and it can be switched off.
- **At any time** the PC shows who is connected, and *End session* ends it at once.

## Updates

Both apps ask GitHub for the newest release: the PC a minute after its start and then hourly, the Android app when it is opened. If there is
one, they show its version and what is new, and ask. *Later* means tomorrow on the PC.

The PC app accepts a download only with this project's signature (ECDSA P-256 over the version and the file's SHA-256), so
that nobody can pass off an older or foreign file. Android only installs an update signed with the same key as the app.

## Numbers

Measured on one pair of devices, an ASUS ROG Ally by cable and an HONOR Pad 9 over 5 GHz Wi-Fi, with a moving picture filling the screen.
[All results](06-test-results.md) say how and with which version.

| | |
|---|---|
| Delay from screen to screen | 39 to 43 ms, the last step predicted by Android |
| Pictures per second on the tablet, of 120 | about 113 |
| Packets lost over five minutes | 0.03 to 0.16 %, repaired |
| From opening the app to the desktop | 0.5 to 2 s |
| Memory of the waiting PC program | about 3 MB |
| Size of the PC program / Android app | 2.6 MB / 5.2 MB |

## Limits

- Windows 10 and 11, 64-bit, on the PC. Android 9 and newer.
- Gaming Mode has been tried on one tablet with a test window, not with a real game yet. Nor have controllers:
  they were checked through Windows' own interface for them. They do not vibrate yet.
- USB devices: written and tested with simulated and emulated ones only. No real device, no iPhone and not the driver in Windows.
- No sound, no printing, no second screen at the same time. The screen to show can be chosen.
- One device at a time.
- Only within one network. Guest networks often keep devices apart; then the two cannot see each other.
- Protected films stay black, because Windows does not hand them out.
- Tested on real devices with AMD graphics and one tablet; on emulated phones and tablets with Android 9, 12 and 16. Intel, NVIDIA
  and Qualcomm graphics use a standard way through Windows that was tested with AMD's driver only.

## Protocol

Enough to write another client. The Rust crate [shared/client](../shared/client) contains a complete one without any
platform code; a new app has to add decoding, drawing and input.

**Finding the PC.** The PC announces `_lanremote._tcp` by mDNS and broadcasts to UDP 52714: `LANRMT01`, then a message with the first
8 bytes of the SHA-256 of its key, its name, its port and whether it is busy. This is a hint only. Identity is proven by the handshake.

**Control, TCP 52712.** Handshake `Noise_XX_25519_ChaChaPoly_BLAKE2s` with the prologue `LAN-Remote 1`. Messages are encoded with
[postcard](https://postcard.jamesmunns.com/wire-format). New fields and messages are only ever added at the end.

| Step | Client | PC |
|---|---|---|
| 1 | `Hello`: version, name, model | `Hello` |
| 2 | `Open`: Session, Files, Test or Usb | Welcome, or the wish to pair |
| 3, once | `PairStart`, `PairConfirm` (SPAKE2, bound to this handshake) | The same |
| 4 | `Start`: wishes, screen, its two UDP ports | `Started`: media keys, format, size, speed |
| 5 | `Stats` once a second, `Keyframe`, `Resend`, `Change` | `Stats`, `Cursor`, changes, notices |

**Datagrams.** `[counter, 8 bytes][ciphertext][tag, 16 bytes]`, AES-128-GCM, one key per direction and socket. The PC sends first, so that its
firewall needs no rule for UDP.

**Video** (UDP 52710 on the PC), 20 bytes before 1360 bytes of data: picture number, time of capture, time encoding took, length, keyframe flag, block,
piece, number of repair pieces. Blocks have up to 100 pieces of data. Video is an Annex B stream without B-pictures.

**Games.** If the PC's hello says that it knows Gaming Mode, the client sends `Gaming` with its wishes and its decoders. `Changed` tells the new stream. Video then has
24 bytes before up to 1400 bytes of data: picture number, time of capture, time until encoded, length, kind, block, piece, number of repair pieces, how many pictures back the one it
builds on is, and the last input that had been applied. The client answers on the input socket with the last picture it could use, what is missing, and whether it needs a picture built around the gap.

**Other devices.** `Start` names the client's decoders, and the PC answers with a format both have, see [Any PC with any Android device](09-devices.md). If the PC's
hello says `adapts`, the client sends `Device` when its screen or its decoders change.

**Input** (UDP 52711): the client's clock, the pointer shape it knows, the number of the first event, then all events not yet confirmed: move, move by,
button, wheel, key, character, release all, controller on or off, its buttons and triggers, one of its sticks. Positions run from 0 to 65535 across the screen. The answer carries the PC's clock, the
number of the next event, and position, visibility and shape of the pointer, which the client draws itself.

**Files** use a connection of their own: `Offer`, `Accept` with the position to continue from, `Data` up to 60 KB, `End` with the SHA-256, `Done`.

**USB devices**, if the PC's hello says `usb`: a connection for each. Each message starts with one byte: 0 for a note (`Offer` with the
device's descriptors, `Asking`, `Attached`, `Alive`, `End` with the reason), 1 for a USB/IP message as the Linux kernel documents it. [More](10-usb.md)

## The code

| Folder | Content |
|---|---|
| [shared/protocol](../shared/protocol) | Messages, packets, repair, encryption, files. Used by both sides |
| [shared/client](../shared/client) | A session from the client's side, without platform code |
| [windows-host](../windows-host) | The PC program, in Rust. A little C++ for AMD's interfaces |
| [android-client](../android-client) | The Android app: Kotlin with Compose for the interface, Rust for network and decoding |
| [benchmarks](../benchmarks) | The measurements that led to the choice of technology |
| [tests](../tests), [tools](../tools) | Playing gestures on a device, signing releases |

Why things are the way they are is in [Architecture](04-architecture.md), how to build them in [Building](building.md).

**Planned:** clients for Windows, macOS and iOS.
