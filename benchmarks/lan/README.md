# LAN benchmark

Runs on the Ally against the app in `../tablet`. All traffic is started from the Ally, so Windows
Firewall needs no new rule.

```
cmake -S . -B build && cmake --build build --config Release
lan ping  <tablet ip>          # round trips at 1, 8, 20 and 100 ms intervals, about 50 s
lan video <tablet ip> [0|2]    # 120 bursts per second at 30 to 180 Mbps; 2 = low-latency Wi-Fi lock
lan tcp   <tablet ip>          # bulk throughput both ways
```

"Frame sent -> all packets confirmed" includes the trip back of one small packet. Clocks on the two
devices are not synchronised, so one-way times are estimates.
