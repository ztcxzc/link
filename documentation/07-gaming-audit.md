# Gaming Mode: audit before building

What the streaming path did in version 0.4.3, where the time goes when a game runs, and what follows from that for a second
profile. Written on 1 January 2027, before any streaming code was changed. What came of it is in [Gaming Mode](08-gaming-mode.md).

**In short:** the video format is not the problem. With a game keeping the graphics chip busy, encoding itself stays at about
3.5 ms. What grows is the small step before it that turns the picture into video colours: it waits in line behind the game's own
drawing and nearly triples the time on the PC. The second weakness is a lost picture, which stops everything until a complete new start has
arrived.

Measured on a ROG Ally (Ryzen Z1 Extreme, AMD driver library 1.4.37) with drawn, game-like scenes, not with a real game. Somebody was using
the PC through LAN Remote during the timing runs, which shares the encoder with them; every variant had the same conditions.

## The path of a picture today

| Step | How | Waits, copies, queues |
|---|---|---|
| Capture | DXGI Desktop Duplication, 8 bit, on the display's own chip | No copy for the encoder. One copy when the next picture is fetched |
| Colours | Pixel shader, BGRA to NV12, or the video unit if that fails | **Queues behind the game's drawing** |
| Encode | AMD AMF, otherwise Windows' Media Foundation (NVIDIA, Intel, Qualcomm), then the processor. HEVC, otherwise H.264 | The thread waits until the picture is done |
| Packets | 1360 bytes each, Reed-Solomon parity of at least 3 %, AES-128-GCM | The last 8 pictures are kept for repeats. Every packet is filled to full size |
| Send | One system call for each packet, marked as live video for the Wi-Fi | Same thread as all steps above, so nothing is captured meanwhile |
| Collect (tablet) | Pictures are released strictly in order | **One incomplete picture holds back all later ones**, for up to 40 ms |
| Decode | MediaCodec to the display surface, low-latency decoder preferred | Up to 12 pictures may wait, and none is skipped, however old |
| Show | Handed over at once | Waits for the next refresh: up to 8.3 ms at 120 Hz |

- **Rhythm:** the PC starts each picture so that it is decoded about 1 ms before the tablet's refresh.
- **Newest first:** on the PC only the newest picture is ever encoded. There is no queue there.
- **Rate:** constant rate with a buffer of one picture, between 1.5 Mbps and the chosen limit. It adapts to one report per second.
- **Repair:** parity first, then up to three requests for what is missing, then a request for a new start. These requests travel over TCP to
  the background program and from there to the streaming process.
- **Negotiation:** the tablet chooses format, size and speed. The PC falls back by itself if it cannot make that format. The tablet does not say what
  it can decode, and there is only one profile.
- **Numbers:** averages over half a second on the PC and one second on the tablet. Averages hide exactly the stutter that matters in games.

## Input

| Step | How |
|---|---|
| Touch, mouse, pen | Delivered without waiting for the display's rhythm, sent at once from the thread that received it |
| Transport | Own UDP socket. Each packet repeats everything not yet confirmed, every 12 ms until it is |
| PC | Own thread at the highest priority, applied with `SendInput`. Independent of capture and encoding |

Two things are missing for games:

1. **Relative mouse movement is turned into a position.** Games that hold the pointer to look around read movement, not positions, and get nothing useful.
2. **Game controllers are not supported at all.**

Video cannot starve input on the PC, because they share neither thread nor socket. The time from a touch to the visible reaction has never been measured.

## What the hardware offers

The encoder was asked directly (`encoder_lab caps`).

| | HEVC | AV1 | H.264 |
|---|---|---|---|
| Largest picture | 8192x4352 | 8192x4352 | 4096x4096 |
| B-pictures | not offered | no | yes |
| Kept (long-term) references | up to 16 | up to 5 | yes |
| Output in parts while still encoding | slices | tiles | slices |
| Gradual refresh instead of a new start | yes | yes | yes |
| Looking ahead | yes | yes | yes |

What the tablet, a HONOR Pad 9 with Android 14, says about its decoders:

| | HEVC | H.264 | AV1 |
|---|---|---|---|
| In hardware | yes | yes | **no**, a program only, up to 2048x2048 |
| With low latency | yes, a decoder of its own | yes, a decoder of its own | no |
| Largest picture | 4096x2176 | 4096x2176 or more | 2048x2048 |
| Promised speed | 120 at 1920x1080, 30 at 3840x2160 | the same at 1920x1080 | not stated |
| Measured by the maker at 1920x1080 | 209 per second | 193 per second | not stated |

The promise does not cover 2560x1600 at 120 per second, which it nevertheless shows in everyday use.

## Measured

### Time from a finished picture to finished video

2560x1600 at 120 per second, HEVC, 80 Mbps, in ms. "Busy" means that another program draws as fast as it can, in 200 commands for each picture.

| Colours made by | Chip idle, median / 95 % | Chip busy, median / 95 % |
|---|---|---|
| Nobody (already in video colours) | 3.6 / 5.2 | 3.5 / 5.5 |
| Pixel shader, as today | 3.8 / 5.2 | **9.7 / 13.6** |
| The same, process at high graphics priority | | 9.7 / 13.0 |
| The same, process at realtime graphics priority | | 7.0 / 7.7 |
| The encoder's own conversion | 3.4 / 5.4 | 6.5 / 11.1 |
| **Compute queue** | 4.8 / 6.8 | **5.2 / 7.0** |

Each number is the median of two to five alternating runs of two seconds, except the encoder's own conversion on the busy chip, which ran once.
Every run is in `benchmarks/results/path-time.jsonl`. The compute queue costs about 1 ms more while nothing else is drawing, so it is right for games only.

### Quality of the formats

VMAF (higher is better, 100 is the original), average of 72 pictures, AMD's balanced preset:

| Scene | Mbps | HEVC | AV1 | H.264 |
|---|---|---|---|---|
| Turning fast | 30 | 89.8 | 91.2 | 81.8 |
| | 60 | 96.2 | 97.0 | 91.8 |
| | 100 | 99.1 | 99.4 | 96.6 |
| Running | 30 | 88.5 | 88.5 | 80.8 |
| | 60 | 92.8 | 93.4 | 87.8 |
| | 100 | 95.3 | 95.8 | 91.8 |
| A new place four times per second | 60 | 95.6 | 95.2 | 93.4 |
| Night with film grain | 60 | 98.4 | 98.3 | 97.8 |

AV1 is at most 1.4 points ahead of HEVC. H.264 needs about 1.6 times the data for the PSNR that HEVC has at 60 Mbps.

### After three lost pictures

Scene "running", 80 Mbps. PSNR in dB before the loss, for the first picture after it, and for the twelve after that:

| | Before | First | Then |
|---|---|---|---|
| HEVC, nothing done | 39.6 | 23.7 | 21.4 |
| **HEVC, next picture built on a kept reference** | 39.6 | **39.2** | **39.2** |
| AV1, the same | 39.8 | 39.4 | 39.3 |
| H.264, the same | 38.6 | 20.5 | 21.5 |

Keeping references costs nothing measurable (VMAF 94.4 with and without). The first picture after the loss is about 12 % larger than usual.
H.264 does not recover this way on this chip and needs a new start. The pictures were decoded by ffmpeg; the tablet's decoder still has to prove the same.

### From the PC's screen to the tablet's

Averages from [Test results](06-test-results.md), 2560x1600 at 120 per second, without a game running: 39 to 43 ms in all. Encoding takes 3 to 5 of them, the way 1 to 5,
decoding 11 to 12, and the rest is mostly waiting for the display. Percentiles do not exist yet.

## Bottlenecks, largest first

1. Decoding and showing on the tablet, together more than half of the delay.
2. Colours waiting behind the game: about 6 ms more in the median, 8 ms more at 95 %.
3. A lost picture: up to 40 ms of waiting, then a request, then a complete new start.
4. Pictures that are already too old are still decoded and shown.
5. Reactions once per second to a network that changes within milliseconds.

## Risks

- **Old and new app versions** refuse each other when the protocol changes. Both apps offer updates, and the message says what to do.
- **Other graphics chips:** only AMD could be tested. Everything new needs a fallback to what works today.
- **The compute queue** needs Direct3D 12. If it is missing, the pixel shader stays.
- **Kept references** depend on the tablet's decoder. If it fails, a new start has to do.
- **Realtime graphics priority** takes time from the game. The compute queue hardly needs it.

## What will be built

A second engine beside the present one. Everyday streaming keeps its own loop, settings and repair.

| Part | Everyday (unchanged) | Gaming |
|---|---|---|
| Colours | Pixel shader | Compute queue |
| Encoder | Today's settings | Own settings, each chosen by measurement |
| After a loss | Repeats, then a new start | One repeat if it can still be in time, otherwise the next picture builds on a kept reference |
| Order | Every picture | A picture that is too old is skipped |
| Adapting | Once per second | Several times per second, with its own limit for the data rate |
| Requests from the tablet | Through the background program | Directly to the streaming process, on the input socket |
| Mouse | Positions | Real movement while a game holds the pointer |
| Numbers | Averages | Percentiles for each step |

Game detection runs on the PC. Both sides agree on format and size before the switch, and the tablet shows which profile is active.
