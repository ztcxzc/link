# Tablet benchmark

A temporary Android app that measures hardware decoding and answers the LAN benchmark. It is a
measuring tool, not the start of the client. Uninstall it when done.

```
./build.sh <output-dir>                      # needs build-tools 36.1.0, android-34, a JDK 17+
adb install <output-dir>/bench.apk
bench dump hevc 2560 1440 120 60 480 f.bin hard   # on the Ally, from ../host-pipeline
adb push f.bin jobs.txt /sdcard/Android/data/dev.lanremote.bench/files/
adb shell am start -n dev.lanremote.bench/.Bench  # writes files/result.txt, ends with DONE
./display.sh <adb serial> 11                 # decoded -> on screen, while a job plays
adb uninstall dev.lanremote.bench
```

Each line of `jobs.txt`: `codec mime width height fps file operatingRate lowLatency mode`, for example
`c2.qti.hevc.decoder.low_latency video/hevc 2560 1440 120 f.bin 120 1 paced`.

Without `jobs.txt` the app listens on UDP 52790 and TCP 52791 for `../lan`, with no authentication.
Only run it on a trusted network, and only while testing.
