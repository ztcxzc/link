# LAN Remote

Your Windows PC on your Android tablet or phone, over your own Wi-Fi. You see the PC's screen and control
it by touch, mouse or keyboard, with very little delay.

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

## Good to know

- **Permission prompts and the lock screen** can be answered from the tablet. You can switch that off on the PC under Security.
- **The PC's screen** takes the tablet's shape while you are connected, and its own again afterwards.
- **Updates:** both apps tell you when there is a new version, and install it when you say so.
- **Files and text:** send files both ways, and copy on one device to paste on the other.
- **To remove it:** Windows Settings, Apps, LAN Remote.

## More

- [Everything about LAN Remote](documentation/about.md): features, design, colours, technology and security
- [Test results](documentation/06-test-results.md)
- [Building it yourself](documentation/building.md) and [helping](CONTRIBUTING.md)

LAN Remote is free software under the [MIT License](LICENSE). It uses the [work of others](THIRD-PARTY.md).
It is not connected to Microsoft, Google, AMD or any other company named here.
