# Work of others in LAN Remote

LAN Remote's own code is under the GNU General Public License, version 3 only ([LICENSE](LICENSE), [COPYRIGHT](COPYRIGHT)).
**The work listed here is not.** It keeps its own copyright and its own license. If you pass LAN Remote on, pass these
notices on as well.

All licenses below may be combined with GPL-3.0-only. What needs attention is under [Notes](#notes).

## Files in this repository

| Component | Version | Copyright | License | How it is used |
|---|---|---|---|---|
| [AMD AMF headers](https://github.com/GPUOpen-LibrariesAndSDKs/AMF) | 1.5.3 | Advanced Micro Devices, Inc. | [MIT, with a notice about standards](windows-host/third_party/amf/LICENSE.txt) | Compiled into the PC app |
| [AMD ADLX headers](https://github.com/GPUOpen-LibrariesAndSDKs/ADLX) | 2.0.0.125 | Advanced Micro Devices, Inc. | [MIT](windows-host/third_party/adlx/LICENSE.txt) | Compiled into the PC app |
| [Lucide](https://github.com/lucide-icons/lucide) and [Feather](https://github.com/feathericons/feather) icons | not recorded | Lucide Icons and Contributors; Cole Bemis | [ISC and MIT](documentation/licenses/Lucide-and-Feather.txt) | Icons in the Android app (`Ui.kt`), partly changed |
| [Barlow](https://github.com/jpt/barlow) | 1.408 | The Barlow Project Authors | [OFL-1.1](documentation/design/OFL-Barlow.txt) | Font in the PC app |
| [IBM Plex Mono](https://github.com/IBM/plex) | 2.3 | IBM Corp., reserved font name "Plex" | [OFL-1.1](documentation/design/OFL-IBMPlexMono.txt) | Font in the PC app |
| [Schibsted Grotesk](https://github.com/schibsted/schibsted-grotesk) | 1.100 | The Schibsted-Grotesk Project Authors | [OFL-1.1](documentation/design/OFL-SchibstedGrotesk.txt) | Font in the Android app and on the website |

## Rust libraries

Fetched from crates.io while building and linked into the apps. The table names the authors; every copyright notice and full
license text is in the [files the apps carry](#how-the-notices-reach-the-user). Rust's own standard library (The Rust Project contributors,
[MIT OR Apache-2.0](https://github.com/rust-lang/rust/blob/master/COPYRIGHT)) is linked in as well.

<!-- crates -->
| Crate | Version | Authors | License | In |
|---|---|---|---|---|
| [aead](https://crates.io/crates/aead/0.5.2) | 0.5.2 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [aes](https://crates.io/crates/aes/0.8.4) | 0.8.4 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [aes-gcm](https://crates.io/crates/aes-gcm/0.10.3) | 0.10.3 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [ahash](https://crates.io/crates/ahash/0.7.9) | 0.7.9 | Tom Kaitchuck | MIT OR Apache-2.0 | PC and Android |
| [blake2](https://crates.io/crates/blake2/0.10.6) | 0.10.6 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [block-buffer](https://crates.io/crates/block-buffer/0.10.4) | 0.10.4 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [bytes](https://crates.io/crates/bytes/1.12.2) | 1.12.2 | Carl Lerche, Sean McArthur | MIT | Android |
| [cesu8](https://crates.io/crates/cesu8/1.1.0) | 1.1.0 | Eric Kidd | Apache-2.0 OR MIT | Android |
| [cfg-if](https://crates.io/crates/cfg-if/1.0.5) | 1.0.5 | Alex Crichton | MIT OR Apache-2.0 | PC and Android |
| [chacha20](https://crates.io/crates/chacha20/0.9.1) | 0.9.1 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [chacha20poly1305](https://crates.io/crates/chacha20poly1305/0.10.1) | 0.10.1 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [cipher](https://crates.io/crates/cipher/0.4.4) | 0.4.4 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [cobs](https://crates.io/crates/cobs/0.3.0) | 0.3.0 | Allen Welkie, James Munns | MIT OR Apache-2.0 | PC and Android |
| [combine](https://crates.io/crates/combine/4.6.10) | 4.6.10 | Markus Westerlind | MIT | Android |
| [cpufeatures](https://crates.io/crates/cpufeatures/0.2.17) | 0.2.17 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [crypto-common](https://crates.io/crates/crypto-common/0.1.7) | 0.1.7 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [ctr](https://crates.io/crates/ctr/0.9.2) | 0.9.2 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [curve25519-dalek](https://crates.io/crates/curve25519-dalek/4.1.4) | 4.1.4 | Isis Lovecruft, Henry de Valence | BSD-3-Clause | PC and Android |
| [digest](https://crates.io/crates/digest/0.10.7) | 0.10.7 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [embedded-io](https://crates.io/crates/embedded-io/0.4.0) | 0.4.0 | The embedded-io authors | MIT OR Apache-2.0 | PC and Android |
| [embedded-io](https://crates.io/crates/embedded-io/0.6.1) | 0.6.1 | The embedded-io authors | MIT OR Apache-2.0 | PC and Android |
| [generic-array](https://crates.io/crates/generic-array/0.14.7) | 0.14.7 | Bartłomiej Kamiński, Aaron Trent | MIT | PC and Android |
| [getrandom](https://crates.io/crates/getrandom/0.2.17) | 0.2.17 | The Rand Project Developers | MIT OR Apache-2.0 | PC and Android |
| [ghash](https://crates.io/crates/ghash/0.5.1) | 0.5.1 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [hashbrown](https://crates.io/crates/hashbrown/0.12.3) | 0.12.3 | Amanieu d'Antras | MIT OR Apache-2.0 | PC and Android |
| [hkdf](https://crates.io/crates/hkdf/0.12.4) | 0.12.4 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [hmac](https://crates.io/crates/hmac/0.12.1) | 0.12.1 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [inout](https://crates.io/crates/inout/0.1.4) | 0.1.4 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [instant](https://crates.io/crates/instant/0.1.13) | 0.1.13 | sebcrozet | BSD-3-Clause | PC and Android |
| [itoa](https://crates.io/crates/itoa/1.0.19) | 1.0.19 | David Tolnay | MIT OR Apache-2.0 | PC |
| [jni](https://crates.io/crates/jni/0.21.1) | 0.21.1 | Josh Chase | MIT OR Apache-2.0 | Android |
| [jni-sys](https://crates.io/crates/jni-sys/0.3.1) | 0.3.1 | Steven Fackler | MIT OR Apache-2.0 | Android |
| [jni-sys](https://crates.io/crates/jni-sys/0.4.1) | 0.4.1 | Steven Fackler, Robert Bragg | MIT OR Apache-2.0 | Android |
| [libc](https://crates.io/crates/libc/0.2.192) | 0.2.192 | Not named in the package | MIT OR Apache-2.0 | Android |
| [libm](https://crates.io/crates/libm/0.2.16) | 0.2.16 | Alex Crichton, Amanieu d'Antras, Jorge Aparicio, Trevor Gross | MIT | PC and Android |
| [lock_api](https://crates.io/crates/lock_api/0.4.14) | 0.4.14 | Amanieu d'Antras | MIT OR Apache-2.0 | PC and Android |
| [log](https://crates.io/crates/log/0.4.35) | 0.4.35 | The Rust Project Developers | MIT OR Apache-2.0 | Android |
| [lru](https://crates.io/crates/lru/0.7.8) | 0.7.8 | Jerome Froelich | MIT | PC and Android |
| [memchr](https://crates.io/crates/memchr/2.8.4) | 2.8.4 | Andrew Gallant, bluss | Unlicense OR MIT | PC and Android |
| [ndk-sys](https://crates.io/crates/ndk-sys/0.6.0+11769913) | 0.6.0+11769913 | The Rust Windowing contributors | MIT OR Apache-2.0 | Android |
| [once_cell](https://crates.io/crates/once_cell/1.21.4) | 1.21.4 | Aleksey Kladov | MIT OR Apache-2.0 | PC and Android |
| [opaque-debug](https://crates.io/crates/opaque-debug/0.3.1) | 0.3.1 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [parking_lot](https://crates.io/crates/parking_lot/0.11.2) | 0.11.2 | Amanieu d'Antras | Apache-2.0 OR MIT | PC and Android |
| [parking_lot_core](https://crates.io/crates/parking_lot_core/0.8.6) | 0.8.6 | Amanieu d'Antras | Apache-2.0 OR MIT | PC and Android |
| [poly1305](https://crates.io/crates/poly1305/0.8.0) | 0.8.0 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [polyval](https://crates.io/crates/polyval/0.6.2) | 0.6.2 | RustCrypto Developers | Apache-2.0 OR MIT | PC and Android |
| [postcard](https://crates.io/crates/postcard/1.2.0) | 1.2.0 | James Munns | MIT OR Apache-2.0 | PC and Android |
| [qrcodegen](https://crates.io/crates/qrcodegen/1.8.0) | 1.8.0 | Project Nayuki | MIT | PC |
| [rand_core](https://crates.io/crates/rand_core/0.6.4) | 0.6.4 | The Rand Project Developers, The Rust Project Developers | MIT OR Apache-2.0 | PC and Android |
| [reed-solomon-erasure](https://crates.io/crates/reed-solomon-erasure/6.0.0) | 6.0.0 | Darren Ldl | MIT | PC and Android |
| [ring](https://crates.io/crates/ring/0.17.14) | 0.17.14 | Brian Smith, The BoringSSL Authors and others | Apache-2.0 AND ISC | PC and Android |
| [scopeguard](https://crates.io/crates/scopeguard/1.2.0) | 1.2.0 | bluss | MIT OR Apache-2.0 | PC and Android |
| [serde](https://crates.io/crates/serde/1.0.230) | 1.0.230 | Erick Tryzelaar, David Tolnay | MIT OR Apache-2.0 | PC and Android |
| [serde_core](https://crates.io/crates/serde_core/1.0.230) | 1.0.230 | Erick Tryzelaar, David Tolnay | MIT OR Apache-2.0 | PC and Android |
| [serde_json](https://crates.io/crates/serde_json/1.0.158) | 1.0.158 | Not named in the package | MIT OR Apache-2.0 | PC |
| [sha2](https://crates.io/crates/sha2/0.10.9) | 0.10.9 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [smallvec](https://crates.io/crates/smallvec/1.16.7) | 1.16.7 | The Servo Project Developers | MIT OR Apache-2.0 | PC and Android |
| [snow](https://crates.io/crates/snow/0.9.7) | 0.9.7 | Jake McGinty, trevp | Apache-2.0 OR MIT | PC and Android |
| [spake2](https://crates.io/crates/spake2/0.4.0) | 0.4.0 | Brian Warner | MIT OR Apache-2.0 | PC and Android |
| [spin](https://crates.io/crates/spin/0.9.9) | 0.9.9 | Mathijs van de Nes, John Ericson, Joshua Barretto | MIT | PC and Android |
| [subtle](https://crates.io/crates/subtle/2.6.1) | 2.6.1 | Isis Lovecruft, Henry de Valence | BSD-3-Clause | PC and Android |
| [thiserror](https://crates.io/crates/thiserror/1.0.69) | 1.0.69 | David Tolnay | MIT OR Apache-2.0 | Android |
| [thiserror](https://crates.io/crates/thiserror/2.0.28) | 2.0.28 | David Tolnay | MIT OR Apache-2.0 | PC and Android |
| [typenum](https://crates.io/crates/typenum/1.20.1) | 1.20.1 | Paho Lurie-Gregg | MIT OR Apache-2.0 | PC and Android |
| [universal-hash](https://crates.io/crates/universal-hash/0.5.1) | 0.5.1 | RustCrypto Developers | MIT OR Apache-2.0 | PC and Android |
| [untrusted](https://crates.io/crates/untrusted/0.9.0) | 0.9.0 | Brian Smith | ISC | PC and Android |
| [winapi](https://crates.io/crates/winapi/0.3.9) | 0.3.9 | Peter Atashian | MIT OR Apache-2.0 | PC |
| [windows](https://crates.io/crates/windows/0.61.3) | 0.61.3 | Microsoft | MIT OR Apache-2.0 | PC |
| [windows-collections](https://crates.io/crates/windows-collections/0.2.0) | 0.2.0 | Not named in the package | MIT OR Apache-2.0 | PC |
| [windows-core](https://crates.io/crates/windows-core/0.61.2) | 0.61.2 | Microsoft | MIT OR Apache-2.0 | PC |
| [windows-future](https://crates.io/crates/windows-future/0.2.1) | 0.2.1 | Not named in the package | MIT OR Apache-2.0 | PC |
| [windows-link](https://crates.io/crates/windows-link/0.1.3) | 0.1.3 | Microsoft | MIT OR Apache-2.0 | PC |
| [windows-numerics](https://crates.io/crates/windows-numerics/0.2.0) | 0.2.0 | Not named in the package | MIT OR Apache-2.0 | PC |
| [windows-result](https://crates.io/crates/windows-result/0.3.4) | 0.3.4 | Microsoft | MIT OR Apache-2.0 | PC |
| [windows-strings](https://crates.io/crates/windows-strings/0.4.2) | 0.4.2 | Microsoft | MIT OR Apache-2.0 | PC |
| [windows-threading](https://crates.io/crates/windows-threading/0.1.0) | 0.1.0 | Microsoft | MIT OR Apache-2.0 | PC |
| [zeroize](https://crates.io/crates/zeroize/1.9.2) | 1.9.2 | The RustCrypto Project Developers | Apache-2.0 OR MIT | PC and Android |
| [zmij](https://crates.io/crates/zmij/1.0.23) | 1.0.23 | David Tolnay | MIT | PC |

Only used while building, and not part of the apps: cc 1.16.0 (MIT OR Apache-2.0), curve25519-dalek-derive 0.1.1 (MIT OR Apache-2.0), find-msvc-tools 0.1.18 (MIT OR Apache-2.0), jni-sys-macros 0.4.1 (MIT OR Apache-2.0), proc-macro2 1.0.113 (MIT OR Apache-2.0), quote 1.0.47 (MIT OR Apache-2.0), rustc_version 0.4.1 (MIT OR Apache-2.0), same-file 1.0.6 (Unlicense OR MIT), semver 1.0.28 (MIT OR Apache-2.0), serde_derive 1.0.230 (MIT OR Apache-2.0), shlex 2.0.1 (MIT OR Apache-2.0), syn 2.0.119 (MIT OR Apache-2.0), syn 3.0.14 (MIT OR Apache-2.0), thiserror-impl 1.0.69 (MIT OR Apache-2.0), thiserror-impl 2.0.28 (MIT OR Apache-2.0), unicode-ident 1.0.27 ((MIT OR Apache-2.0) AND Unicode-3.0), version_check 0.9.5 (MIT OR Apache-2.0), walkdir 2.5.1 (Unlicense OR MIT), windows-implement 0.60.2 (MIT OR Apache-2.0), windows-interface 0.59.3 (MIT OR Apache-2.0), winresource 0.1.34 (MIT).
<!-- /crates -->

## Android libraries

Fetched from Google's and Maven's repositories while building and packed into the Android app. All of them declare the
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0). Copyright: The Android Open Source Project for `androidx`,
JetBrains s.r.o. and contributors for `org.jetbrains`, Google for `com.google.guava`, The JSpecify Authors for `org.jspecify`.

<!-- android -->
| Group | Version | Libraries |
|---|---|---|
| androidx.activity | 1.13.0 | activity, activity-compose, activity-ktx |
| androidx.annotation | 1.4.1 | annotation-experimental |
| androidx.annotation | 1.9.1 | annotation, annotation-jvm |
| androidx.arch.core | 2.2.0 | core-common, core-runtime |
| androidx.autofill | 1.0.0 | autofill |
| androidx.collection | 1.5.0 | collection, collection-jvm, collection-ktx |
| androidx.compose.animation | 1.11.3 | animation, animation-android, animation-core, animation-core-android |
| androidx.compose.foundation | 1.11.3 | foundation, foundation-android, foundation-layout, foundation-layout-android |
| androidx.compose.runtime | 1.11.3 | runtime, runtime-android, runtime-annotation, runtime-annotation-android, runtime-retain, runtime-retain-android, runtime-saveable, runtime-saveable-android |
| androidx.compose.ui | 1.11.3 | ui, ui-android, ui-geometry, ui-geometry-android, ui-graphics, ui-graphics-android, ui-text, ui-text-android, ui-unit, ui-unit-android, ui-util, ui-util-android |
| androidx.concurrent | 1.1.0 | concurrent-futures |
| androidx.core | 1.0.0 | core-viewtree |
| androidx.core | 1.18.0 | core, core-ktx |
| androidx.customview | 1.0.0 | customview-poolingcontainer |
| androidx.documentfile | 1.0.0 | documentfile |
| androidx.dynamicanimation | 1.0.0 | dynamicanimation |
| androidx.emoji2 | 1.4.0 | emoji2 |
| androidx.graphics | 1.0.1 | graphics-path |
| androidx.interpolator | 1.0.0 | interpolator |
| androidx.legacy | 1.0.0 | legacy-support-core-utils |
| androidx.lifecycle | 2.9.4 | lifecycle-common, lifecycle-common-jvm, lifecycle-livedata, lifecycle-livedata-core, lifecycle-livedata-core-ktx, lifecycle-process, lifecycle-runtime, lifecycle-runtime-android, lifecycle-runtime-compose, lifecycle-runtime-compose-android, lifecycle-runtime-ktx, lifecycle-runtime-ktx-android, lifecycle-viewmodel, lifecycle-viewmodel-android, lifecycle-viewmodel-ktx, lifecycle-viewmodel-savedstate, lifecycle-viewmodel-savedstate-android |
| androidx.loader | 1.0.0 | loader |
| androidx.localbroadcastmanager | 1.0.0 | localbroadcastmanager |
| androidx.navigationevent | 1.0.0 | navigationevent, navigationevent-android, navigationevent-compose, navigationevent-compose-android |
| androidx.print | 1.0.0 | print |
| androidx.profileinstaller | 1.4.0 | profileinstaller |
| androidx.savedstate | 1.3.2 | savedstate, savedstate-android, savedstate-compose, savedstate-compose-android, savedstate-ktx |
| androidx.startup | 1.1.1 | startup-runtime |
| androidx.tracing | 1.2.0 | tracing |
| androidx.transition | 1.6.0 | transition |
| androidx.versionedparcelable | 1.1.1 | versionedparcelable |
| androidx.window | 1.5.0 | window, window-core, window-core-android |
| com.google.guava | 1.0 | listenablefuture |
| org.jetbrains | 23.0.0 | annotations |
| org.jetbrains.kotlin | 2.4.0 | kotlin-stdlib |
| org.jetbrains.kotlinx | 1.7.3 | kotlinx-serialization-core, kotlinx-serialization-core-jvm |
| org.jetbrains.kotlinx | 1.9.0 | kotlinx-coroutines-android, kotlinx-coroutines-core, kotlinx-coroutines-core-jvm |
| org.jspecify | 1.0.0 | jspecify |
<!-- /android -->

## Parts of the system

These are not included. The apps use the copy that is on the device.

| Component | Owner | How it is used |
|---|---|---|
| Windows: Direct3D, Media Foundation, WinHTTP and others | Microsoft | System libraries |
| AMD's `amfrt64.dll` and `amdadlx64.dll` | AMD | Loaded while running, if AMD's graphics driver has installed them |
| Video encoders and decoders | Makers of the graphics chip and the device | Called through Windows, Android or AMF |
| usbip-win2, only for USB devices | Vadym Hrynchyshyn, BSD 2-Clause | Its driver and its `usbip.exe`, if the user has installed them. Started as a program of its own, nothing of it is copied or linked |
| Android: MediaCodec and others | Google and the device's maker | System libraries |

Building needs Microsoft's C++ compiler and Windows SDK, and the Android SDK and NDK, each under its own terms. The compiler's
runtime is linked into the PC app.

The pages in `documentation/design` were exported from Google Stitch. Opened in a browser, they load Tailwind CSS and
fonts from the internet. They are not part of the apps.

## How the notices reach the user

| App | In the download | In the app |
|---|---|---|
| Windows | [licenses.txt](windows-host/res/licenses.txt) is part of the program. Setup also puts it into the program's folder as `Licenses.txt` | Settings, Open source licenses |
| Android | [licenses.txt](android-client/app/src/main/assets/licenses.txt) is in the APK under `assets` | Settings, About, Open source licenses |

What the licenses ask for when an app is passed on without its source, and how that is met:

| License | Asks for | Met by |
|---|---|---|
| MIT, ISC, BSD-3-Clause, BSD-2-Clause | Copyright notice and license text | Both, from each package's own files, including those of code it has taken in |
| Apache-2.0 | License text, and the content of a `NOTICE` file if there is one | The text once. No library in the Android app has such a file; Kotlin's project notice is included anyway |
| OFL-1.1 | Copyright notice and license with every copy of the font | Both. The fonts are unchanged and keep their names |
| Unicode-3.0 | Copyright and permission notice | Both, for the tables in Rust's standard library |
| BSL-1.0 | Nothing for compiled programs | The text is included anyway |
| Unlicense | Nothing | The text is included anyway |
| Apache-2.0 WITH LLVM-exception | Nothing for what a compiler puts into a program | This is the unwinding code from Android's NDK, which is not listed in the app |

## AMD

Checked on 2027-01-01, on a PC with AMD's driver 32.0.21013.11001.

**What is in LAN Remote:** the header files of AMF and ADLX, which AMD publishes under the MIT License. They describe how to call AMD's
driver. Their texts are above and in the PC app.

**What is not:** two libraries that the program calls if they are there.

| File | What for | Where it comes from |
|---|---|---|
| `amfrt64.dll` | Encoding video | AMD's graphics driver |
| `amdadlx64.dll` | Adding a screen size | AMD's graphics driver |

- Neither is in this repository, in the installer or in the program, which contains only their names. Its list of imported
  libraries does not have them either. They are loaded from Windows' system folder while running.
- The driver's own installation file lists both, and on the PC checked the files in the system folder are the driver's. Users do not have to
  install anything for LAN Remote.
- Without them LAN Remote still works. Video then goes through Windows' own interface, and no screen size is added.
- The files are not free software. AMD licenses them with the driver, under its own terms. We have not found a statement by AMD
  about programs under the GPL.

**What follows.** LAN Remote does not distribute AMD's files, so AMD's terms for passing them on do not come into play. The MIT License of the
headers is compatible with GPL-3.0-only.

**What stays open.** The GPL asks whoever passes on a program to provide the source of the libraries it is specifically designed to
require, except "System Libraries". Two things speak for no problem here: the program does not require these files, and they come with the
driver, which is part of the system on such a PC. But the GPL's definition speaks of a "major essential component of the specific
operating system", and whether a graphics driver from its maker is one has not been decided anywhere we know of. We leave this as
an open question. There is no special permission for AMD's files added to the license.

## Notes

- **Patents.** H.264 and HEVC are covered by patents of others. LAN Remote contains no encoder or decoder of its own and
  grants no right to such patents. AMD says the same in its notice about standards.
- **FFmpeg.** AMF's license mentions FFmpeg (LGPL-2.1). That is about parts of AMF that are neither in this
  repository nor in the apps.
- **AMD's driver libraries** are explained under [AMD](#amd).
- **Choices.** Where a library offers several licenses ("OR"), each of them may be combined with GPL-3.0-only.

The Rust and Android tables and both files with licenses are written by `python tools/third-party.py`. Run it after changing a dependency.
It stops at any license it does not know.
