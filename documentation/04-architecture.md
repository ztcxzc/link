# Architecture

Requirements: as little delay and as little memory on the PC as possible without losing quality, full control of the
PC, and no work for the person who installs it. No sound. What the project can do is described in [About](about.md).

## Processes on the PC

One small executable with several roles. Memory is only spent while a role is needed.

| Role | Runs | Contains |
|---|---|---|
| Agent | Always, in the tray | Listener, pairing, device list, discovery. No graphics code loaded |
| Stream worker | Only during a session | Capture, encoder, input. The AMD driver is loaded here and leaves with it |
| Window | Only while it is open | The interface, drawn in software so that no graphics driver is loaded |
| Setup | For seconds, after Windows asked for permission | Installing, updating, removing, and switching lock screen access |
| Helper service | For a moment, and only if lock screen access is on | Starts the stream worker as SYSTEM, or sends Ctrl+Alt+Del, then stops |

The installer `LAN-Remote-Setup.exe` is the same file under another name.

The agent cannot shrink to nothing: Windows starts no program because a network packet arrived, so something
has to listen. While idle it hands its unused memory back to Windows.

A crash in the encoder or the interface therefore cannot take the agent down.

## Decisions

| Area | Choice | Reason |
|---|---|---|
| Capture | DXGI Desktop Duplication | Measured 3 ms faster at p50, at a full 120 fps |
| Games | A second way from the screen to the tablet, used only while a game is in front. See [Gaming Mode](08-gaming-mode.md) | What helps a game would cost everyday use memory and data, so that one stays as it is |
| Encoder | AMD AMF called directly. On other chips, or if that fails, the driver's encoder through Media Foundation, then the other video format, then the processor at up to 1920x1200 and 30 fps | AMF is the quickest on AMD: 3.8 ms against 4.5 to 4.8 through Windows. Media Foundation is the one way every maker supports, without a library for each. The app says so when the processor has to do it |
| Codec | HEVC, with H.264 as fallback. Balanced preset | The tablet has no hardware AV1 decoder. HEVC and H.264 decode equally fast there, and HEVC measured better in quality |
| Copies | The encoder reads Windows' own duplication texture; it is copied only when the next picture is fetched | Encoding took 3.9 ms instead of 6.8 ms in a test on an otherwise idle PC |
| Frame timing | The tablet reports its refresh times; the PC starts each picture so that it is decoded about 1 ms before a refresh | A picture that just misses a refresh waits a whole one |
| Decoder | `c2.qti.hevc.decoder.low_latency`, straight to the display surface | Measured 2.4 ms faster than the normal decoder |
| Resolution | 2560x1600 at 120 fps, or 60 fps if the tablet holds the app at 60 Hz | One dot on the PC is one dot on the tablet. At 1920x1200, enlarging kept only 78 % of the contrast at edges |
| Bitrate | Up to 80 Mbps by default, adaptive. A cut that does not help is taken back; one that does stops at what got through | Loss and delay on Wi-Fi are often not caused by our own data, and sending less then only costs quality. 120 Mbps works, but loses more packets |
| Slow networks | Below about 10 Mbps half the pictures, below 4 a quarter. A picture is waited for as long as it still arrives, up to 1 s | Few bits make few clear pictures or many unreadable ones |
| Colours | A small shader turns the desktop into video colours (BT.709, rounded to nearest) before the encoder | AMD's own converter rounds down, which made dark greys slightly green |
| Text | Grey instead of coloured smoothing while the tablet is connected | Video stores colour at half resolution, so coloured edges turn into uneven grey |
| Wi-Fi | Android's low-latency lock on the tablet; the PC marks its packets as live video | The marking alone brought pictures 3 to 4 ms sooner and cut losses to a third at 100 Mbps. Spreading packets out in time made things worse |
| Host | Rust, blocking threads, no async runtime. The AMD encoder is called through a small C++ shim, because AMD publishes C++ headers only | No garbage collector, no runtime, smallest memory use |
| Host interface | Own drawing code on GDI and DirectWrite, instead of WinUI 3 | WinUI 3 alone needs far more memory than the rest of the host |
| Android app | Kotlin with Jetpack Compose; Rust through the NDK for network and decoding | Native UI, with the frame path outside the Java heap |
| Shared code | One Rust crate for protocol, packets, recovery and encryption | Both ends run the same tested code |
| Connecting by itself | While its first page is open, the tablet tries the paired PCs once a second and opens the first that answers. Cancel and Leave stop this until the app is opened again | An answer on the control port proves more than an announcement and is faster than waiting for one |
| Display size | The agent gives the desktop the tablet's exact size, for this Windows session only, and notes the old mode in a file. If Windows does not offer the size, it is added through AMD's driver interface (ADLX). The monitor keeps its own signal, and the graphics chip scales the desktop to it | Sharp and full on the tablet, slightly soft on the monitor meanwhile. After a crash or power cut, the old mode returns. Uninstalling removes the added size |
| Closing the PC app | Quit in the tray ends the session. An update or a restart of the PC only pauses it, and the tablet reconnects | Otherwise every update would need a tap on the tablet |
| Discovery | mDNS through Windows' own service, plus a UDP broadcast and manual address | Multicast works on this network today; broadcast covers routers that filter it |

## Transport

| | WebRTC | Own UDP protocol |
|---|---|---|
| Buffering | Has a jitter buffer built for the internet | We decide per frame |
| Loss recovery | Retransmission, FEC, keyframes | FEC plus encoder reference control, no large keyframes |
| Encoder control | Through its own encoder layer | Direct AMF access |
| Cost | Large dependency on both platforms | We must build and test it |

**Recommendation: our own UDP protocol.** On one local network, WebRTC's main strengths (crossing
NAT, relays, browser support) are not needed. This is an engineering judgement and not a
measurement: WebRTC has not been benchmarked here.

Five independent channels:

| Channel | Transport | Behaviour |
|---|---|---|
| Video | UDP 52710 | Late frames are dropped, never queued |
| Input | UDP 52711, own socket, high priority | Sent immediately; clicks and keys repeated until acknowledged |
| Control | TCP 52712 with a Noise XX session | Reliable, ordered |
| Files | Own TCP connection, same encryption | Rate limited while a session is active |
| USB devices | Own TCP connection for each, same encryption | Every request exactly once; see [USB](10-usb.md) |

The host listens on one TCP port only, 52712. It opens both UDP flows itself, towards the tablet, so
the firewall needs no UDP rule.

**Noise instead of TLS 1.3:** both devices already hold each other's keys after pairing, so certificates
add nothing. Noise XX (X25519, ChaCha20-Poly1305) gives the same protection with far less code.

## Security

- Pairing uses the six digit code in a password-authenticated key exchange (SPAKE2), so the code cannot be
  guessed offline from recorded traffic.
- Each side checks the other's key on every connection. If the tablet does not know the PC, it asks to be
  introduced, and the code is needed even if the PC already knows the tablet.
- Each device keeps its own key: Android Keystore on the tablet, Windows DPAPI on the PC.
- Media and input packets use authenticated encryption with per-session keys and replay protection.
- Updates of the PC program are signed with ECDSA P-256 over version and SHA-256. The downloaded file is kept open against
  changes from the check until it has been installed.
- The host accepts connections from the local subnet only, and binds to the chosen adapter.
- Lock screen access is switched on by Setup, with the one permission it asks for anyway, and can be switched off under
  Security. Without it, a permission prompt freezes the picture and somebody has to walk to the PC. The lock screen and permission prompts are visible to SYSTEM
  only, so switching it on adds a Windows service that starts the stream worker as SYSTEM and stops
  again. It exists only for the copy in Program Files, which programs without administrator rights
  cannot replace. The two sides talk over pipes only SYSTEM can open, and the worker checks that the
  other end is the same program.
- Ctrl+Alt+Del needs the Windows policy `SoftwareSASGeneration`. It is set when lock screen access is
  switched on, and put back to its earlier value when it is switched off.

## Latency budget and targets

Written before the apps existed.

1440p, HEVC, 60 Mbps, typical (p50) values in ms:

| Stage | Panel at 60 Hz, today | Panel at 120 Hz | Basis |
|---|---|---|---|
| Capture and encode | 12.8 | 12.8 | measured |
| Network, one way | 4.4 | 4.4 | estimated from measured round trips |
| Decode | 11.4 | 11.4 | measured |
| Decoded to on screen | 19.7 | about 10 | measured at 60 Hz; 120 Hz is an estimate |
| **Total** | **about 48** | **about 39** | sum of the above, an estimate |

The stages were measured separately, not as one running system. Touch input, the panel's response
time and the desktop app's own drawing time come on top.

| Target | p50 | p95 |
|---|---|---|
| Host present to tablet present, panel at 120 Hz | 40 ms or less | 55 ms or less |
| Host present to tablet present, panel at 60 Hz | 50 ms or less | 65 ms or less |
| Control round trip while video is running | 8 ms or less | 13 ms or less |

The panel at 120 Hz and pictures timed to its refresh have both been added since. [Test results](06-test-results.md) has
what was reached: 39 to 43 ms with full-screen motion at 2560x1600.
