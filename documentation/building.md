# Building

Everything is built on Windows. The scripts use the tools of a normal Android Studio installation.

| Needed | Version used |
|---|---|
| Rust, MSVC toolchain, with the targets `aarch64-linux-android`, `armv7-linux-androideabi` and `x86_64-linux-android` | stable |
| Visual Studio Build Tools with C++ | for AMD's encoder headers |
| Android Studio with SDK 36 and an NDK | see `android-client/build-native.sh` |

## Windows host

```
cargo test
cargo build --release -p lan-remote
```

The result is `target/release/lan-remote.exe`, a single file. It runs as it is. Under the name
`LAN-Remote-Setup.exe` the same file installs itself to Program Files.

Tests that need a desktop and an AMD encoder are left out by default:

```
cargo test -p lan-remote --test session real_stream -- --ignored --nocapture
cargo test --release -p lan-remote --lib memory -- --ignored --nocapture
```

## Load tests

```
cargo build --release -p lan-remote --features trace --target-dir target/trace --bins --example stress
target/trace/release/examples/stress all small
```

This streams a moving picture that exists only in graphics memory over a deliberately bad network, and then floods the host
with strangers, garbage and files. Without `small` it uses the full size at 120 pictures per second.

Gaming Mode has measurements of its own, described [in its report](08-gaming-mode.md#repeating-the-measurements).

`cargo run --release --example testhost -- 52812 some-folder` starts a second host for trying apps in an emulator, where
it is reached at `10.0.2.2:52812`. It leaves the PC's screen alone and devices can only watch.

## Android client

```
bash android-client/build-native.sh
bash android-client/gradle.sh :app:assembleRelease
```

The release build is signed with the key named in `.lan-remote/signing.properties` in the user's
home folder (`file`, `password`, `alias`). Without that file it is signed with Android's debug key,
which is fine for trying it out, but such an app cannot be updated by a properly signed one.

**Keep a copy of the `.lan-remote` folder.** If the key is lost, updates can no longer be installed over
the existing app. It must never be added to the repository.

## Licenses of others

After adding, removing or updating a library, a font or an icon, run

```
python tools/third-party.py
```

It rewrites the lists in `THIRD-PARTY.md` and the license files both apps carry and show. `tools/release.sh` stops if they are
out of date.

## Trying gestures on the real tablet

`tests/gestures/play.py` plays touches, mouse and keyboard on the tablet connected through adb, using
Android's own `uinput` tool:

```
python tests/gestures/play.py pinch 1280 800 400 1000 300 sleep 500 tap 2 900 700
```

## Releasing a version

1. Raise the version in `Cargo.toml` and in `android-client/app/build.gradle.kts` (name and code).
2. `bash tools/release.sh 1.2.3` builds both apps into `dist/`, makes sure that they do not contain your user name, and
   signs the installer. The PC app checks that signature before it updates itself.
3. Publish a normal release with the tag `v1.2.3` and all three files. Start the notes with up to three short points
   (`- ` and at most 64 characters), because the apps show those when they offer the update.

Both apps look at the newest release that is not marked as a preview. A fork needs its own key: put its public half into
`windows-host/res/update-key.bin`, and change the address in `windows-host/src/update.rs` and `Updates.kt`.
