# Host pipeline benchmark

Measures the Windows half of the video path on the real machine: desktop capture, AMD hardware
encoding, and the two combined.

```
git clone --depth 1 https://github.com/GPUOpen-LibrariesAndSDKs/AMF.git
cmake -S . -B build -G "Visual Studio 18 2026" -A x64 -DAMF_INCLUDE_DIR=<AMF>/amf/public/include
cmake --build build --config Release

build/Release/bench caps               # what the driver reports
build/Release/bench encode [seconds]   # submit -> bitstream
build/Release/bench capture [seconds]  # Present() -> frame available
build/Release/bench pipeline [seconds] # Present() -> bitstream
```

Run the modes one at a time with other GPU work closed; they share one GPU. `capture` and
`pipeline` show a small animated window in the top left corner while they run.

Capture times start at the test window's `Present()` call, so they include the wait for the next
vertical sync and desktop composition (one refresh is 8.33 ms at 120 Hz). They are not the cost of
the capture API alone.

Results are in [../results](../results).
