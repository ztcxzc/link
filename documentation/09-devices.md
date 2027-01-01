# Any PC with any Android device

How the two devices find out what they can do together, what was there before, what changed on 1 January 2027, and what nobody has
tried yet. It was written by comparing the code with the other documents. No device is known by its name anywhere in this.

## How it is decided

```
PC, once per chip and driver            Android, once per version of Android
  encodes 40 pictures per format          asks MediaCodec for hardware decoders
  finds the largest size that works       decodes a few pictures with each
            |                                          |
            +-------> encoders.dat      Start: wishes, screen, decoders
                            \              /
                          choose.rs on the PC
            only what both do, quickest together first
                               |
              opened for real; if it fails, the next one
                               |
      Changed: format, size, speed  -->  the decoder is opened; if it fails,
                                         Device: decoders without it, and again
```

- **Format:** [choose.rs](../shared/protocol/src/choose.rs) adds the time of encoder and decoder at the wanted size. HEVC leads. AV1 has to be
  0.5 ms quicker, H.264 4 ms, because it needs 1.6 times the data. What was not measured cannot win. Everyday use chooses between
  HEVC and H.264, Gaming Mode also takes AV1. If the user picks H.264, H.264 it is.
- **Size:** the screen's own dots, if the decoder takes them. On screens finer than 430 dots per inch an even share of them, but not
  less than 1080 lines. The PC never enlarges. If its encoder is too slow for the size, it takes three quarters.
- **Shape:** the PC's desktop takes the device's shape if the display can. Otherwise the picture gets bars, never a stretched image.
- **Speed:** up to 120, never more than the screen shows or the decoder promises.
- **While connected:** data rate, repair data and pictures per second follow the network. Format and size only change when a decoder
  or encoder fails or cannot keep up, or when the screen changes. Each such change costs a short break, so they are not used for fine tuning.

## What was there, and what was missing

| | State before | Now |
|---|---|---|
| Android's hardware decoders, asked and timed | Worked | The same |
| PC encoders proven by encoding, with fallbacks down to the processor | Worked | The same |
| Speed of the PC's encoders | Missing | Measured once per chip, driver and version, in a process of its own (1.4 s here, 0.2 s if nothing changed) |
| Choice by both devices | Only in Gaming Mode, and only by the decoder's time | Both modes, same code, both times |
| PC told of the decoders in everyday use | Missing. **Bug:** H.264 could fall back to HEVC on a device without a decoder for it | Fixed |
| A decoder that does not start, in everyday use | **Bug:** only the picture got smaller, which does not help | The other format |
| Screens larger than 2560 x 1600 | Cut to three quarters or less | Their own size |
| Another screen, folding, other resolution during a session | **Bug:** only the built-in screen was looked at, and only at the start | Followed at once |
| The PC's shape after unfolding | Judged by the shape for the folded device | Judged by the owner's own |
| 60, 90 and 120 Hz, and makers that hold apps at 60 | Worked | The same |
| Round trip, jitter, loss, delay per picture, heat, and a data rate that follows | Worked | The same |
| Gaming Mode | Worked with a test window, see [its report](08-gaming-mode.md) | Also counts the encoder's time |

**Left out on purpose**

- CPU model, amount of memory, Windows build: nothing would be decided by them. What counts is measured directly.
- A virtual display: needs a signed driver of its own. Without one, NVIDIA and Intel PCs use a size their monitor offers, or bars.
- 10 bits and HDR: the tested tablet's decoder has no reserve for it at full size. Windows turns HDR desktops into normal colours.
- A new size for every dip of the network: each change is a break, and above about 10 Mbps size was not what limited quality.

## Protocol

Version 1 as before. `Start` ends with the decoders, `HostInfo` with `adapts`, and there is a new message `Device` with screen and decoders, sent only
to PCs that set `adapts`. Older apps and PCs work with newer ones as they did; a test covers both directions of the messages.

## Tried, and not tried

| | Real hardware | Emulator or test program | Not at all |
|---|---|---|---|
| PC | AMD (ROG Ally): HEVC, H.264, AV1 through AMF; Windows' own way to the same chip; the processor | | **NVIDIA, Intel, Qualcomm, two graphics chips** |
| Android | HONOR Pad 9, with version 0.5.2 | Android 9, 12 and 16; a device without HEVC; a move from 1280 x 800 to a 2176 x 1812 screen and back | **Other makers' chips, real foldables, 90 and 144 Hz; a decoder that fails, on a real device** |
| Network | Cable with 5 GHz | Loss, jitter, narrow and silent networks | **2.4 and 6 GHz** |

Measured for this on the ROG Ally, 1920 x 1072, half of all pictures at most: HEVC 1.9 ms, H.264 1.9 ms, AV1 1.7 ms. The picture was plain, so
a moving desktop takes longer; the numbers serve to compare the formats.

## When it counts as working

| | Goal | Checked by |
|---|---|---|
| Format | Never one without a decoder; the other one within 8 s of a failure | `the_format_fits_both_devices`, real encoders over a real connection |
| Other data rate, or news that changes nothing | No break in the picture | The same test |
| New screen | Right shape and size without a new connection | By hand in the emulator |
| Waiting PC program | About 3 MB, as before | 3.1 to 3.3 MB on 2 January 2027, with a session running |
| Own display settings after a session | Exactly the owner's | By hand on one AMD PC, earlier. **Open for NVIDIA and Intel** |
| Delay on the HONOR Pad 9 | Not above the 39 ms (estimated) of 0.5.0 | 38 ms (estimated) in both modes, 2560 x 1600 in HEVC, 120 pictures per second of a moving test picture, 15 seconds each |
| Each new pair of devices | 10 minutes at the chosen speed, 99 % of pictures shown | **Open**, needs the devices |

## Risks

- A decoder can promise a size and then be slow. The app then asks for less, as before.
- Sizes above 2560 x 1600 are new and mean more work for both devices.
- A decoder that fails once is avoided until the app is opened anew, even if the cause has passed.
