# Gaming Mode

How the second streaming profile works, which settings won, and what was measured. The state of things before it is in the
[audit](07-gaming-audit.md). Written on 1 January 2027.

**In short**

- **Winner on the tested PC:** HEVC at a constant rate, with a buffer of one picture, no B-pictures, and two kept references for repairs. AV1 and
  H.264 are encoded equally quickly. AV1 looks the same as HEVC, and H.264 needs about 1.6 times the data for the same quality.
- **Where it helps:** when the game keeps the graphics chip busy, and when the network loses packets in rows or is too narrow.
- **Where it does not:** on an idle PC with a clean network both profiles are equally quick. Radio silence freezes both for equally long.
- **On the real tablet:** it works with HEVC at 2560x1600 and 120 pictures per second. With an idle graphics chip it is no quicker than everyday streaming, about 39 ms in both (estimated).
- **Not proven yet:** a real game, and the time from a touch to the visible reaction, which has not been measured with a camera.
  Apart from the section about the tablet, all results come from the PC alone, or from an emulator where it says so.

## How it works

| Part | Everyday | Gaming |
|---|---|---|
| Colours and scaling | Pixel shader | Direct3D 12 compute queue, which does not wait behind the game's drawing. Otherwise the pixel shader |
| Capture and encoding | One after the other | The next picture gets its colours while the last one is still waiting. Only the newest is encoded |
| Sending | Same thread | Own thread, so that repeats do not wait for the encoder |
| After a loss | Repeats, then a complete new start | A repeat, and at once a picture built on one that surely arrived. Whichever comes first is shown |
| Pictures that are late | All are shown | Skipped once the tablet is more than 16 ms behind (8, 16 or 33 can be chosen) |
| Data rate | Judged once per second | Judged many times per second, by delay. Loss alone only adds repair data |
| Limit | 80 Mbps at first | 150 Mbps at first, 60 to 250 can be chosen. Size, speed, quality and format are separate too |
| Requests from the tablet | Through the background program | Straight to the streaming process, with the input |
| Mouse | Positions | Real movement |
| Numbers | Averages | 50, 90, 95, 99 % and the maximum of each step |

Everyday streaming keeps its own loop and settings. It stops when a game begins and goes on with the same settings afterwards. The one
change that reaches both profiles is a larger receive buffer on the tablet.

### When it starts

The PC looks at the program in front: Windows' own list of games, the folders of the game stores, files and windows of common engines, and programs
that own the whole screen. Launchers, browsers and editors are excluded by name. Only names, places and the registry are read, never another program's memory.

- A game has to be in front for 0.8 s.
- Something else has to be in front for 6 s before the game counts as over. If the game closes, it is over at once.
- Overlays such as the Xbox Game Bar change nothing.
- The tablet can choose Automatic, Always or Off. Both devices show which profile is active.

### How the format is chosen

1. The tablet lists its hardware decoders with their largest size and speed, and how long a trial took if there was one.
2. The PC drops formats that cannot do the wanted size and speed.
3. HEVC comes first. AV1 only comes before it if the tablet measured it at least 0.5 ms quicker. H.264 is last.
4. If the encoder does not open or fails, the next format is used. Graphics chips other than AMD's use Windows' own interface, without kept references.

## Which encoder settings won

Measured with drawn, game-like scenes at 2560x1600, 120 pictures per second and 80 Mbps on a ROG Ally (Ryzen Z1 Extreme, AMD AMF). Scenes: 1 turning fast, 2 running,
3 a new place four times per second, 5 fine text. One setting was changed at a time. Quality is the average of 72 pictures.

| Setting (HEVC) | Result | Decision |
|---|---|---|
| Constant rate | Largest picture 84 to 121 KB | **Used** |
| Variable rate with a peak | Single pictures up to 894 KB, VMAF down to 93.5 in scene 3 | Rejected |
| Variable rate limited by delay | Same quality within 0.1, same sizes | No gain |
| Buffer of half, two or four pictures instead of one | VMAF differs by 0.05 at most in scenes 1 to 3 | One picture |
| Usage ultra-low latency | Largest picture 121 KB | **Used** |
| Usage low latency, or low latency with high quality | Single pictures up to 895 and 801 KB | Rejected |
| Preset speed, balanced or quality | VMAF differs by 0.7 at most in scenes 1 to 3 | Balanced. The setting Quality changes it |
| Adaptive quantisation (VBAQ) | VMAF 0.1 to 0.5 lower in scenes 1 to 3 | Left at the driver's choice, which is off |
| Encoding each picture twice (pre-encode) | 0.5 ms more, VMAF up to 0.3 lower in scenes 1 to 3 | Off |
| More references, deblocking, motion boost | No gain | Driver's defaults |
| Looking ahead (pre-analysis) | Gave no picture at all without waiting for later ones | Impossible without extra delay |
| B-pictures | HEVC does not offer them on this chip | Off everywhere, because they wait for later pictures |
| Four slices for each picture | No difference in time or quality | One |
| Two kept references | No measurable cost | **Used** |

- **AV1:** the better preset takes 9.4 instead of 2.8 ms for at most 0.2 points of VMAF. Motion boost made scene 5 much worse (PSNR 27.2 instead of 37.5 dB).
- **H.264:** VBAQ cost up to 2.3 points of VMAF. It cannot build on kept references here, so a loss needs a new start.
- **Gradual refresh** is offered by the chip but was not compared. Kept references already repair a loss with one picture of nearly usual size.

### 10 bits instead of 8

Gaming Mode sends 8 bits per colour. The chip's video unit also makes HEVC Main 10, and with the same data that looks better, although the desktop itself has 8 bits.
80 Mbps at 2560x1600 and 120 per second, 48 pictures per scene. Scene 4 is a dark one:

| Scene | VMAF, 8 and 10 bits | PSNR | Visible steps (CAMBI, 0 is none) |
|---|---|---|---|
| 1 turning fast | 98.4 and 99.5 | 44.7 and 46.9 dB | 0.4 and 0 |
| 2 running | 94.3 and 98.2 | 41.3 and 43.1 dB | 0.9 and 0 |
| 3 a new place four times per second | 95.3 and 99.5 | 38.8 and 39.3 dB | 5.2 and 0.4 |
| 4 night | 98.5 and 100 | 44.0 and 44.5 dB | 11.5 and 1.2 |
| 5 fine text | 99.0 and 99.0 | 36.1 and 36.2 dB | 0.1 and 0 |

- **Fair comparison:** these are compared with an original of 10 bits. With one of 8 bits, 10 bits win in scenes 1 to 4 as well.
- **Time:** 3.1 to 3.2 and 3.2 to 3.4 ms in the median of three runs each, without the change of colours, while another stream ran.
- **Not built in yet.** The tablet's hardware decodes it, but at 2560x1600 and 120 per second without reserve, see below. Whether the difference is visible there has not been looked at.

### A smaller picture on a slow network

Gaming Mode lowers the data rate by itself, but not the size of the picture. Full size against 1920x1200 and 1600x1000, enlarged again, in VMAF:

| Scene | 10 Mbps | 20 Mbps | 40 Mbps |
|---|---|---|---|
| 1 turning fast | **71.8**, 68.4, 67.4 | **84.0**, 77.8, 76.3 | **92.4**, 84.0, 82.2 |
| 2 running | **77.0**, 62.5, 59.6 | **84.5**, 68.1, 64.7 | **90.3**, 72.3, 68.5 |
| 3 a new place four times per second | **89.4**, 71.3, 67.7 | **93.2**, 74.1, 70.1 | **95.0**, 75.3, 71.2 |
| 5 fine text | 86.0, **97.1**, 95.8 | 96.6, **99.0**, 98.4 | 99.0, **99.7**, 99.5 |

In the three moving scenes full size was better at every rate. SSIM sees it slightly the other way round, and a smaller size wins for fine text. A change of size also needs a new encoder and a complete new
picture, at the very moment when the network is weak. It is therefore not done. Below 10 Mbps it was not measured.

Each chip needs its own answers. These settings are used on AMD only.

### The three formats

| | HEVC | AV1 | H.264 |
|---|---|---|---|
| VMAF, turning fast, 60 Mbps | 96.2 | 97.0 | 91.8 |
| VMAF, running, 60 Mbps | 92.8 | 93.4 | 87.8 |
| VMAF, new places, 60 Mbps | 95.6 | 95.2 | 93.4 |
| VMAF, night with grain, 60 Mbps | 98.4 | 98.4 | 97.8 |
| Encoding in a complete stream, median of three runs, ms | 2.6, 2.7, 3.3 | 2.3, 3.0, 3.1 | 2.6, 2.6, 2.7 |
| Repairs without a new start | yes | yes | no |
| Sizes | any | steps of 64x16 on this chip | any |

The differences in time are smaller than those between runs, so the tablet's decoder decides. The HONOR Pad 9 has no hardware
decoder for AV1, as its own list says. HEVC is therefore the format used there.

VMAF reaches 100 for fine text even where PSNR shows clear differences, so it is no guide there.

## Results

### A busy graphics chip

From a finished picture to finished video, while another program draws as fast as it can (2560x1600, 120 per second, HEVC):

| | Median | 95 % |
|---|---|---|
| Everyday, pixel shader | 9.7 ms | 13.6 ms |
| Gaming, compute queue | 5.2 ms | 7.0 ms |

On an idle chip the compute queue is about 1 ms **slower**. This is a drawn load and not a real game.

### A whole stream on a bad network

Real colours, encoder, encryption and repair with HEVC at 2304x1440, 120 per second, 100 Mbps, over this PC's internal network, made worse on purpose. The picture was drawn in
graphics memory instead of being captured from the screen, and nobody decoded it. A second stream to a tablet was using about a quarter of the encoder. Three runs of 8 seconds each, all of them shown:

| Network | Time frozen in ms, everyday | Gaming | Pictures per second, everyday | Gaming |
|---|---|---|---|---|
| 1 % lost singly | 0, 0, 0 | 0, 0, 0 | 120 | 120 |
| 1 % lost in rows of 8 | 55, 21, 34 | 0, 29, 21 | 120 | 120 |
| 1 % lost in rows of 40 | 91, 87, 93 | 0, 71, 52 | 120 | 119 to 120 |
| Only 60 Mbps get through | 0, 0, 0 | 98, 0, 21 | 102 to 103 | 118 to 120 |
| Radio with silences | 1152, 1258, 743 | 1094, 926, 956 | 118 to 120 | 118 to 120 |

- **Frozen** is the sum of all gaps longer than 2.5 pictures.
- **Lost packets:** Gaming Mode stands still for about half as long. It sends 5 to 20 % less video meanwhile and uses the room for repair data.
- **The narrow network** is a trade: Gaming Mode keeps its pictures per second, but two of three runs had short standstills when the rate was cut. Neither profile uses
  such a network well. They settled at 25 to 36 Mbps (gaming) and 29 (everyday) within the 8 seconds, although 60 were possible.
- **Long silences** cannot be repaired by anything. The difference there is smaller than that between runs.
- **On a clean network** 2 of 20 runs of Gaming Mode at this rate had a single gap of 21 to 23 ms. None of the 8 everyday runs had one.

### Delay without a tablet

**Estimate:** from the drawn picture to the next refresh of an imaginary 120 Hz display, without capture and decoding, 4.8 to 12.3 ms in Gaming Mode (medians of the runs) and
9.0 to 12.5 ms in everyday use (averages, which is all it offers). The value depends mostly on how the two screens happen to be shifted
against each other, so it does not show an advantage for either.

| Data rate (HEVC) | On the way, median |
|---|---|
| 60 Mbps | 0.5 ms |
| 100 Mbps | 0.8 ms |
| 150 Mbps | 1.1 ms |
| 250 Mbps | 1.8 ms |

These are times on the internal network. Wi-Fi takes longer, and more data takes proportionally longer there.

**Input** came back within 0.1 ms in the median and about 0.4 ms at 99 %, while video ran at full size. Video does not hold it up.

### How to repair

A **simulation** of 14400 pictures for each case. Share of the time the picture stood still, and the longest gap:

| Network | Everyday way | Only build on a kept picture | **Repeat and build at once, 5 % repair data** |
|---|---|---|---|
| 0.5 % lost in rows of 8 | 0.09 %, 31 ms | 0.86 %, 59 ms | 0 %, 19 ms |
| 1 % lost in rows of 40 | 1.08 %, 46 ms | 2.58 %, 67 ms | 0.21 %, 34 ms |
| 1 % lost in rows of 200 | 1.04 %, 73 ms | 1.05 %, 100 ms | 0.71 %, 125 ms |
| Stalls of 15 ms and rows of 8 | 0.55 %, 34 ms | 8.21 %, 53 ms | 0.49 %, 31 ms |

- **Very long rows** are the exception: less time in all, but the longest single gap was longer than in everyday use.
- **Without repair data** even single losses delay pictures (99 %: 8.6 instead of 3.6 ms). With 20 % instead of 5 % the picture stood still a little less, for 14 % more data.
  Gaming Mode therefore begins with 5 % and adds more while packets are lost.
- **A fault this simulation found:** repeats that came too late were taken for late originals, which made the tablet wait longer and longer. With stalls and losses together
  the picture stood still for 7 % of the time. Repeats are marked now.

### When to skip late pictures

A **pretended** decoder that stands still for 80 ms once per second, for 10 seconds:

| Limit | Pictures that were late | Shown per second |
|---|---|---|
| None | 120 | 119 |
| 33 ms | 49 | 113 |
| **16 ms** | 30 | 113 |
| 8 ms | 20 | 109 |
| 4 ms | 10 | 107 |

Some decoders keep a picture or two back until the next ones come. Those do not count as late. Before that was known, one gap in the emulator was enough to stop the picture for good.

### On the real tablet

HONOR Pad 9 on Wi-Fi, 2560x1600, a full-screen test window in front on the PC that draws 120 pictures per second and keeps the graphics chip mostly idle. Single seconds read from the
PC's own pages, seven in Gaming Mode and six in everyday use. The times compare the clocks of both devices and are **estimates**:

| | Everyday | Gaming |
|---|---|---|
| Pictures per second | 120 | 120 to 121 |
| Altogether, middle sample | 38.6 ms | 38.9 ms |
| Altogether, best and worst sample | 36.6 and 53.7 ms | 33.3 and 50.7 ms |
| Network | 4.2 to 7.5 ms | 2.8 to 7.0 ms |
| Decoding, `c2.qti.hevc.decoder.low_latency` in Gaming Mode | 12.4 to 22.9 ms | 11.6 to 19.0 ms |
| Until the display shows it | 12.6 to 14.4 ms | 11.7 to 14.7 ms |
| Data | 79 to 80 Mbps | 43 to 155 Mbps, repairs included |

- **No winner here.** About two thirds of the time pass in the tablet, and both profiles wait there equally long. Everyday use reports averages, Gaming Mode medians.
- **The slowest pictures** depend on the Wi-Fi. In Gaming Mode 95 % arrived within 38 to 59 ms in six samples and within 75 ms in one.
- **Repairs work on its HEVC decoder:** ten pictures were built around a loss in two of the samples.
- **The game is not slowed down:** the test window drew 119.8 to 119.9 pictures per second in both profiles.

The test window itself stood almost still after every second start, also with no stream running at all. It starts over when that happens, and only the time after it was measured.

### Where the time in the tablet goes

**The decoder is almost at its limit.** Clips of 240 pictures at 80 Mbps, decoded on the tablet by a program of their own (`tools/decoder_lab.py`), so without network and display. The time is the middle and the
95 % value at 120 per second, middle of six rounds:

| Picture | Most per second, 8 and 10 bits | Time with 8 bits | Time with 10 bits |
|---|---|---|---|
| 2560x1600 | **125** and **123** | 12.7, 14.3 ms | 12.9, 15.8 ms |
| 2304x1440 | 153 and 150 | 11.9, 13.2 ms | 12.1, 13.3 ms |
| 2048x1280 | 192 and 188 | 10.7, 12.0 ms | 10.9, 12.5 ms |
| 1920x1200 | 214, not measured | 10.3, 11.0 ms | not measured |

- **Hardly any reserve:** 120 pictures per second are sent at 2560x1600. After a hiccup the decoder catches up by only five pictures per second. When the tablet was busy with other things, 10 bits
  took 2 to 7 ms longer than 8 in some rounds, and as long in others. At 2304x1440 there was no such difference, but that was only measured while it was quiet.
- **The data rate does not matter:** 40, 80 and 150 Mbps took equally long, and the limit is the same at 40 and 80.
- **H.264** is no quicker: 127 per second at most, 12.6 ms.
- **Price of a smaller picture** at 80 Mbps: in VMAF 98, 94 and 96 became 90, 78 and 80 at 2304x1440 in scenes 1 to 3. Fine text did not suffer.

**The display step is 15.0 ms** in the middle, 10.7 at best and 18.7 at 95 %, from Android's own records of 126 pictures. Two reasons:

- Android wants a picture 10.3 ms before it appears (one refresh and 2 ms). That part is fixed.
- The panel is built upright. Android's graphics chip turns every picture of ours by 90 degrees, while the app's own controls already arrive turned and go to the display directly. If the PC turned the
  picture before encoding, this step could go away. Whether that saves time has not been tried.

### What it costs the PC

2304x1440, 120 per second, 100 Mbps, on an otherwise idle PC apart from the second stream. The streaming process only:

| | Processor | Memory | Graphics: 3D | Compute | Video unit |
|---|---|---|---|---|---|
| Everyday, HEVC | 1.4 to 2.1 % | 142 MB | 28 to 29 % | 0 | 28 % |
| Gaming, HEVC | 1.3 to 1.9 % | 182 to 201 MB | 8 to 9 % | 11 % | 28 % |
| Gaming, AV1 | 1.6 to 2.2 % | 184 to 206 MB | 8 % | 11 % | 24 % |
| Gaming, H.264 | 1.0 to 1.7 % | 169 to 204 MB | 8 % | 11 to 12 % | 28 % |

Gaming Mode takes about 9 points less of the graphics chip, and 30 to 60 MB more memory. Temperature and power were not measured.

### Capture

Desktop Duplication delivered a picture 9.3 ms after it was presented, Windows Graphics Capture after 12.2 ms, both at 120 per second in a window. Both profiles use Desktop Duplication.
Games in exclusive or borderless full screen were not compared separately.

## The requirements, one by one

| | Requirement | State |
|---|---|---|
| 1 | Everyday behaves as before | Load tests passed, and its encoder settings are untouched. The larger receive buffer on the tablet is new |
| 2 | Starts with a game | Tested with a full-screen test window on the real devices, not yet with a game being played |
| 3 | Own encoder and transport | Yes |
| 4 | Own data limit | Yes |
| 5 | AV1 only if both devices can | Yes, tested without a real AV1 decoder |
| 6 | HEVC and H.264 as fallbacks | Tested, H.264 also in the emulator |
| 7 | Switching does not damage the stream | Tested, also on the real tablet. ffmpeg found no fault in recordings of all three formats |
| 8 | Everyday returns after the game | Tested |
| 9 | Manual choice | Tested in the emulator |
| 10 | Input stays quick under video | Measured on the internal network |
| 11 | No growing queue | Measured with a pretended decoder |
| 12 | Decoder does not buffer needlessly | Its low-latency decoder is used. It takes 12 to 13 ms and can hardly do more than 120 per second at 2560x1600 |
| 13 | No endless standstill | Tested with lost, delayed and silent networks |
| 14 | Files, clipboard, encryption, connecting | Automated tests passed |

## Not done

- The real tablet: H.264, other decoder settings, a shorter wait for the display, heat
- A camera, for the time from touch to picture
- A real game. The load on the graphics chip was drawn by a test program
- NVIDIA, Intel and Qualcomm
- Controllers in a real game. They work, but were only checked through Windows' own interface for them (XInput), and do not vibrate

## Repeating the measurements

```
cargo build --release --features lan-remote/trace -p lan-remote --example play --example encoder_lab --bin lan-remote --target-dir target/trace
target/trace/release/examples/play 8 codec=hevc,av1,h264 size=2560x1440 fps=120 mbps=100 road=good,rows8,rows40,narrow,radio
target/trace/release/examples/play 10 stall=80 late=4,8,16,33,200 road=good size=2560x1440
powershell -ExecutionPolicy Bypass -File tools/load.ps1
cargo run --release -p lanremote-proto --example road_lab 120
```

`play` draws in graphics memory and leaves the PC's screen alone. With `screen=1` it captures the real screen, where something has to move. `tools/encoder_lab.py` compares encoder settings and needs ffmpeg with VMAF. If a stream is already running, both share the encoder.

| Raw results in [benchmarks/results](../benchmarks/results) | Content |
|---|---|
| `codec-quality`, `hevc-settings`, `av1-h264-settings` | Quality and time of formats and settings |
| `path-time`, `recovery` | Colours on a busy chip, pictures after a loss |
| `formats` | The three formats in a complete stream |
| `bad-networks` | Both profiles on bad networks, three times each |
| `full-size`, `late-limit` | Rates and speeds on a good network, late pictures. The bad networks in `full-size` were measured before the last repair of a fault |
| `repair-simulated` | Ways to repair, simulated |
| `tablet` | The real tablet, read from the PC's pages |
| `ten-bit`, `ten-bit-8-bit-original` | 8 and 10 bits, compared with an original of 10 and of 8 bits |
| `smaller-picture` | Full and smaller sizes at low rates |
| `tablet-decoder`, `tablet-decoder-limit` | The tablet's decoder at 120 per second, and as fast as it can. The first 24 rows of `tablet-decoder` always had the same order, and the next 40 as well |
| `load` | Processor, memory and graphics chip |

In `full-size` the fields `codec` and `size` name what the session began with. The field `way` names the format of the run. The later `formats` names the format really in use.
