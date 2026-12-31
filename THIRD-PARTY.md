# Work of others in LAN Remote

LAN Remote itself is under the [MIT License](LICENSE). It contains or builds on the following.

| What | Used for | License |
|---|---|---|
| [AMD AMF headers](windows-host/third_party/amf) | Video encoding on AMD graphics chips | [AMD's terms, MIT](windows-host/third_party/amf/LICENSE.txt) |
| [AMD ADLX](windows-host/third_party/adlx) | Adding a screen size to the AMD driver | [MIT](windows-host/third_party/adlx/LICENSE.txt) |
| Barlow | Type in the Windows app | [SIL Open Font License 1.1](documentation/design/OFL-Barlow.txt) |
| IBM Plex Mono | Numbers in the Windows app | [SIL Open Font License 1.1](documentation/design/OFL-IBMPlexMono.txt) |
| Schibsted Grotesk | Type in the Android app | [SIL Open Font License 1.1](documentation/design/OFL-SchibstedGrotesk.txt) |
| AndroidX and Jetpack Compose | The Android app's interface | Apache License 2.0 |
| Rust crates | See below | See below |

AMD, HEVC and H.264: the video formats are covered by patents. LAN Remote contains no encoder or decoder
of its own; it uses the ones that Windows, Android and their graphics drivers bring along.

## Rust crates

The exact versions are in [Cargo.lock](Cargo.lock). The ones LAN Remote uses directly are `snow`, `spake2`,
`ring`, `reed-solomon-erasure`, `postcard`, `serde`, `serde_json`, `qrcodegen`, `jni` and `windows`.
All of them, and everything they bring along, are under one or more of these licenses: MIT, Apache 2.0,
BSD 3-Clause, ISC, Unlicense and Unicode 3.0.
