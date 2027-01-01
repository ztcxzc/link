<img src="documentation/brand/icon-512.png" width="96" alt="">

# LAN Remote

Your Windows PC on your Android tablet or phone, over your own Wi-Fi. You see the PC's screen and control
it by touch, mouse or keyboard, with very little delay.

**[See it on the website](https://ztcxzc.github.io/link/)**

- **Quick:** about 40 ms from the PC's screen to the tablet's, at up to 120 pictures per second ([measured](documentation/06-test-results.md)).
- **Private:** everything goes straight from one device to the other, encrypted. No account, no cloud.
- **Light:** the PC app uses about 3 MB of memory while it waits.
- **By itself:** pair once. After that, opening the app opens your desktop.

| Setup on the PC | Settings on a tablet |
|---|---|
| ![The PC shows six digits](documentation/pictures/pc-code.png) | ![Settings with the way back to the desktop](documentation/pictures/tablet-settings.png) |

## Get started

1. **On the PC:** download [LAN-Remote-Setup.exe](https://github.com/ztcxzc/link/releases/latest/download/LAN-Remote-Setup.exe)
   and open it. Press **Install**, then **Yes** when Windows asks.
2. **On the tablet or phone:** scan the code the PC now shows, and install the app.
3. **Type the six digits** the PC shows. That was all.

Both devices have to be in the same network. The PC may be connected by cable, which is even better.

<details>
<summary>Windows or Android warns me. Is that normal?</summary>

Yes. Both warn about every program that does not come from their own store or from a company that pays for a certificate.

- **Windows says "Windows protected your PC":** choose *More info*, then *Run anyway*.
- **Android asks about unknown apps:** allow it for your browser, go back and install.

Every version is built from the code you see here. The PC app only installs updates that carry this project's
signature, and Android only accepts updates signed with the same key.
</details>

## What you need

| | |
|---|---|
| PC | Windows 10 or 11, 64-bit |
| Tablet or phone | Android 9 or newer |
| Network | The same Wi-Fi or router. 5 GHz works best |

LAN Remote uses the video encoder of the PC's graphics chip, whether from AMD, Intel, NVIDIA or Qualcomm.
Only AMD could be [tested](documentation/06-test-results.md) so far; if yours makes trouble,
[please tell us](CONTRIBUTING.md). Without a usable chip the processor does it, with a smaller picture.

## Control

| With your fingers | On the PC |
|---|---|
| Tap | Click |
| Hold, or tap with two fingers | Right click |
| Drag | Drag |
| Drag two fingers | Scroll |
| Pinch | Zoom |
| Tap with three fingers | Middle click |

The grip at the right edge opens a bar with the keyboard, zoom, quality, clipboard, files and more. A mouse,
keyboard or pen on the tablet works too. If you prefer a trackpad, switch to it there.

**Alt+Tab and the Windows key** of a connected keyboard can go to the PC instead of Android: in the app under Settings,
Touch, *Keyboard shortcuts go to the PC*. Android asks you to switch it on yourself.

**Game controllers** connected to the tablet work in the PC's games. For that, the PC needs the free driver
[ViGEmBus](https://github.com/nefarius/ViGEmBus/releases); it is a project of its own and not part of LAN Remote.

**USB devices** plugged into the tablet can be used by the PC as if they were plugged in there. This is new and has
[not been tried with a real device yet](documentation/10-usb.md#what-was-tried). The PC needs the free driver
[usbip-win2](https://github.com/vadimgrn/usbip-win2/releases), also a project of its own.

## Good to know

- **Permission prompts and the lock screen** can be answered from the tablet. You can switch that off on the PC under Security.
- **The PC's screen** takes the tablet's shape while you are connected, and its own again afterwards.
- **Updates:** both apps tell you when there is a new version, and install it when you say so.
- **Games** automatically get a way of streaming of their own, made for little delay. It is new and has not been tried with a real game yet.
- **Files and text:** send files both ways, and copy on one device to paste on the other.
- **To remove it:** Windows Settings, Apps, LAN Remote.

## More

- [Everything about LAN Remote](documentation/about.md): features, design, colours, technology and security
- [How it adapts to different PCs and Android devices](documentation/09-devices.md)
- [USB devices of the tablet, on the PC](documentation/10-usb.md)
- [Test results](documentation/06-test-results.md) and [Gaming Mode](documentation/08-gaming-mode.md)
- [Building it yourself](documentation/building.md) and [helping](CONTRIBUTING.md)

## License

LAN Remote is open source: free software under the [GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`).
Copyright 2026-2027 [ztcxzc](https://github.com/ztcxzc) and the [LAN Remote contributors](AUTHORS.md).

- **You may** use it for anything, read it, change it and pass it on, also for money.
- **If you pass it on,** changed or not, it stays under the same license, and those who get it can have the source code.
- **There is no warranty.**

This is only a summary; the license is what counts. Versions up to 0.4.1 were published under the MIT License.

| | |
|---|---|
| [Copyright](COPYRIGHT) | Who owns what, and the change of license |
| [Work of others](THIRD-PARTY.md) | Libraries, fonts and icons with their own licenses |
| [Contributing](CONTRIBUTING.md) | You are welcome, and you keep your copyright |
| [Name and icon](BRANDING.md) | What to do if you publish your own version |

LAN Remote is not connected to Microsoft, Google, AMD or any other company named here.
