// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// LAN benchmark, host side. Talks to the temporary tablet app in ../tablet.
//   lan ping  <ip>            RTT at several send intervals, with and without the low-latency Wi-Fi lock
//   lan video <ip> [lock]     120 fps video-shaped UDP bursts at several bitrates, plus control RTT during them
//   lan tcp   <ip>            bulk throughput both ways
// All connections are opened from this side, so no inbound firewall rule is needed.
#define NOMINMAX
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <vector>
#pragma comment(lib, "ws2_32")

static double nowMs() {
    static const double f = [] { LARGE_INTEGER q; QueryPerformanceFrequency(&q); return q.QuadPart / 1000.0; }();
    LARGE_INTEGER c; QueryPerformanceCounter(&c); return c.QuadPart / f;
}
static void until(double t) {
    static thread_local HANDLE h = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    double left = t - nowMs();
    if (left > 1.0) { LARGE_INTEGER d; d.QuadPart = -LONGLONG((left - 0.6) * 10000); SetWaitableTimer(h, &d, 0, nullptr, nullptr, FALSE); WaitForSingleObject(h, INFINITE); }
    while (nowMs() < t) YieldProcessor();
}
static sockaddr_in target(const char* ip, int port) {
    sockaddr_in a{}; a.sin_family = AF_INET; a.sin_port = htons(u_short(port)); inet_pton(AF_INET, ip, &a.sin_addr); return a;
}
static SOCKET udp(const char* ip) {
    SOCKET s = socket(AF_INET, SOCK_DGRAM, 0);
    int big = 4 << 20; DWORD to = 300;
    setsockopt(s, SOL_SOCKET, SO_SNDBUF, (char*)&big, sizeof big);
    setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char*)&big, sizeof big);
    setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, (char*)&to, sizeof to);
    auto a = target(ip, 52790); connect(s, (sockaddr*)&a, sizeof a);
    return s;
}
static bool ask(SOCKET s, const char* m, int n, char type, char* reply, int cap) {
    for (int i = 0; i < 10; i++) {
        send(s, m, n, 0);
        for (double end = nowMs() + 300; nowMs() < end;) { int r = recv(s, reply, cap, 0); if (r > 0 && reply[0] == type) return true; if (r <= 0) break; }
    }
    return false;
}
static bool wifiLock(SOCKET s, int mode) { char m[8] = {3, char(mode)}, r[64]; return ask(s, m, 8, 3, r, 64); }

struct Rtt { std::vector<double> v; int sent = 0; };
static void print(const char* name, Rtt r, const std::string& note = "") {
    double sum = 0, jit = 0;
    for (size_t i = 0; i < r.v.size(); i++) { sum += r.v[i]; if (i) jit += std::fabs(r.v[i] - r.v[i - 1]); }
    size_t n = r.v.size();
    auto s = r.v; std::sort(s.begin(), s.end());
    auto p = [&](double q) { return n ? s[std::min(n - 1, size_t(q * (n - 1) + .5))] : -1.0; };
    printf("%-38s %5d %7.2f %7.2f %7.2f %7.2f %7.2f %7.2f %7.2f %6.2f%%  %s\n", name, r.sent, p(0), n ? sum / n : -1, p(.5), p(.95), p(.99), p(1),
           n > 1 ? jit / (n - 1) : -1, r.sent ? 100.0 * (r.sent - int(n)) / r.sent : 0, note.c_str());
    fflush(stdout);
}
static void head(const char* t) { printf("%-38s %5s %7s %7s %7s %7s %7s %7s %7s %7s\n", t, "sent", "min", "avg", "p50", "p95", "p99", "max", "jitter", "lost"); }

static Rtt pings(const char* ip, double interval, int count) {
    SOCKET s = udp(ip);
    std::vector<double> t0(count), t1(count);
    std::atomic<bool> done{false};
    std::thread rx([&] {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        char b[256];
        while (!done) { int r = recv(s, b, sizeof b, 0); double t = nowMs(); if (r >= 8 && b[0] == 0) { int id; memcpy(&id, b + 4, 4); if (id >= 0 && id < count && t1[id] == 0) t1[id] = t; } }
    });
    char m[64] = {};
    double start = nowMs() + 5;
    for (int i = 0; i < count; i++) { until(start + i * interval); memcpy(m + 4, &i, 4); t0[i] = nowMs(); send(s, m, 64, 0); }
    Sleep(400); done = true; rx.join(); closesocket(s);
    Rtt r; r.sent = count;
    for (int i = 0; i < count; i++) if (t1[i]) r.v.push_back(t1[i] - t0[i]);
    return r;
}

static int runPing(const char* ip) {
    SOCKET c = udp(ip);
    if (!wifiLock(c, 0)) { printf("tablet app does not answer\n"); return 1; }
    head("UDP echo, 64 bytes (ms)");
    struct { double iv; int n; } set[] = {{1, 3000}, {8, 500}, {20, 200}, {100, 40}};
    for (int pass = 1; pass <= 2; pass++)
        for (int mode : {0, 2}) {
            wifiLock(c, mode); Sleep(500);
            for (auto& x : set) { char n[80]; snprintf(n, sizeof n, "every %.0f ms, %s, pass %d", x.iv, mode ? "low-latency lock" : "no lock", pass); print(n, pings(ip, x.iv, x.n)); }
        }
    wifiLock(c, 0); closesocket(c);
    return 0;
}

static int runVideo(const char* ip, int lock) {
    SOCKET c = udp(ip); char q[8] = {2}, rep[64];
    if (!wifiLock(c, lock)) { printf("tablet app does not answer\n"); return 1; }
    Sleep(500);
    printf("Wi-Fi lock mode %d, 120 fps, 1200-byte packets, each frame sent as one burst, 6 s per row\n", lock);
    head("frame sent -> all packets confirmed");
    const int fps = 120, secs = 6, frames = fps * secs, size = 1200;
    for (int mbps : {30, 60, 90, 120, 180}) {
        ask(c, q, 8, 2, rep, 64);
        SOCKET s = udp(ip);
        const int per = int(mbps * 1e6 / 8 / fps / size + .5);
        std::vector<double> t0(frames), t1(frames);
        std::atomic<bool> done{false};
        std::thread rx([&] {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            char b[2048];
            while (!done) { int r = recv(s, b, sizeof b, 0); double t = nowMs(); if (r >= 8 && b[0] == 1) { int id; memcpy(&id, b + 4, 4); if (id >= 0 && id < frames) t1[id] = t; } }
        });
        Rtt ctl;
        std::thread ping([&] { ctl = pings(ip, 8, secs * 125 - 60); });
        char p[size] = {1}; uint16_t cnt = uint16_t(per); memcpy(p + 2, &cnt, 2);
        double start = nowMs() + 20;
        for (int f = 0; f < frames; f++) { until(start + f * 1000.0 / fps); memcpy(p + 4, &f, 4); t0[f] = nowMs(); for (int k = 0; k < per; k++) send(s, p, size, 0); }
        ping.join(); Sleep(400); done = true; rx.join(); closesocket(s);
        int got = 0; if (ask(c, q, 8, 2, rep, 64)) memcpy(&got, rep + 4, 4);
        Rtt r; r.sent = frames; int late = 0;
        for (int f = 0; f < frames; f++) if (t1[f]) { r.v.push_back(t1[f] - t0[f]); if (t1[f] - t0[f] > 1000.0 / fps) late++; }
        char n[80], note[160];
        snprintf(n, sizeof n, "%d Mbps, %d packets per frame", mbps, per);
        snprintf(note, sizeof note, "packets lost %.3f%%, frames over 8.3 ms: %d", 100.0 * (frames * per - got) / (frames * per), late);
        print(n, r, note);
        print("  control RTT during it (every 8 ms)", ctl);
    }
    wifiLock(c, 0); closesocket(c);
    return 0;
}

static int runTcp(const char* ip) {
    std::vector<char> buf(1 << 17);
    for (int pass = 1; pass <= 2; pass++) for (char dir : {'D', 'U'}) {
        SOCKET s = socket(AF_INET, SOCK_STREAM, 0); auto a = target(ip, 52791);
        if (connect(s, (sockaddr*)&a, sizeof a)) { printf("connect failed %d\n", WSAGetLastError()); return 1; }
        send(s, &dir, 1, 0);
        double t = nowMs(); int64_t total = 0; int n;
        if (dir == 'D') {
            while (nowMs() < t + 5000 && (n = send(s, buf.data(), int(buf.size()), 0)) > 0) {}
            shutdown(s, SD_SEND); recv(s, (char*)&total, 8, MSG_WAITALL);
        } else while ((n = recv(s, buf.data(), int(buf.size()), 0)) > 0) total += n;
        double sec = (nowMs() - t) / 1000;
        printf("TCP %s, pass %d: %.0f Mbps over %.1f s\n", dir == 'D' ? "Ally -> tablet" : "tablet -> Ally", pass, total * 8 / sec / 1e6, sec);
        closesocket(s);
    }
    return 0;
}

int main(int c, char** v) {
    WSADATA w; WSAStartup(MAKEWORD(2, 2), &w);
    SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
    std::string m = c > 2 ? v[1] : "";
    if (m == "ping") return runPing(v[2]);
    if (m == "video") return runVideo(v[2], c > 3 ? atoi(v[3]) : 2);
    if (m == "tcp") return runTcp(v[2]);
    printf("usage: lan ping|video|tcp <tablet ip>\n");
    return 2;
}
