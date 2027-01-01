// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only
// Runs on the Android device, see decoder_lab.py: decodes clips at their real speed and says how long each picture took.
// With 0 pictures per second: as many as the decoder takes, to find its limit.
//     decoder_lab REPEAT FPS DECODER MIME WIDTH HEIGHT CLIP [DECODER MIME WIDTH HEIGHT CLIP ...]
#include <media/NdkImageReader.h>
#include <media/NdkMediaCodec.h>
#include <algorithm>
#include <atomic>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <deque>
#include <mutex>
#include <string>
#include <sys/resource.h>
#include <thread>
#include <unistd.h>
#include <vector>

static int64_t now() { timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }
struct State { std::mutex m; std::condition_variable c; std::deque<int> free; std::deque<std::pair<int, int>> ready; bool stop = false, bad = false; };

static void run(const char* name, const char* mime, int w, int h, const char* path, int fps) {
    std::vector<uint8_t> b;
    FILE* f = fopen(path, "rb");
    if (!f) { printf("{\"error\":\"no %s\"}\n", path); return; }
    fseek(f, 0, SEEK_END); b.resize(ftell(f)); rewind(f); (void)!fread(b.data(), 1, b.size(), f); fclose(f);
    std::vector<std::pair<size_t, uint32_t>> at;
    for (size_t i = 0; i + 4 <= b.size();) { uint32_t n; memcpy(&n, &b[i], 4); at.push_back({i + 4, n}); i += 4 + n; }
    AImageReader* reader = nullptr; ANativeWindow* window = nullptr;
    AImageReader_newWithUsage(w, h, AIMAGE_FORMAT_PRIVATE, AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE, 5, &reader);
    AImageReader_ImageListener l{nullptr, [](void*, AImageReader* r) { AImage* i = nullptr; if (AImageReader_acquireLatestImage(r, &i) == AMEDIA_OK && i) AImage_delete(i); }};
    AImageReader_setImageListener(reader, &l);
    AImageReader_getWindow(reader, &window);
    AMediaCodec* c = AMediaCodec_createCodecByName(name);
    if (!c) { printf("{\"error\":\"no decoder %s\"}\n", name); AImageReader_delete(reader); return; }
    // The same wishes as format_for() in android-client/native/src/decoder.rs.
    AMediaFormat* o = AMediaFormat_new();
    AMediaFormat_setString(o, "mime", mime);
    for (auto [k, v] : {std::pair{"width", w}, {"height", h}, {"max-input-size", 4 << 20}, {"low-latency", 1}, {"priority", 0}, {"operating-rate", 240}, {"color-standard", 1}, {"color-range", 2}, {"color-transfer", 3},
                        {"vendor.qti-ext-dec-low-latency.enable", 1}, {"vendor.qti-ext-dec-picture-order.enable", 1}}) AMediaFormat_setInt32(o, k, v);
    State s;
    AMediaCodecOnAsyncNotifyCallback cb{
        [](AMediaCodec*, void* u, int32_t i) { auto& s = *(State*)u; std::lock_guard g(s.m); s.free.push_back(i); s.c.notify_all(); },
        [](AMediaCodec*, void* u, int32_t i, AMediaCodecBufferInfo* n) { auto& s = *(State*)u; std::lock_guard g(s.m); s.ready.push_back({i, int(n->presentationTimeUs)}); s.c.notify_all(); },
        [](AMediaCodec*, void*, AMediaFormat*) {},
        [](AMediaCodec*, void* u, media_status_t e, int32_t, const char*) { auto& s = *(State*)u; fprintf(stderr, "error %d\n", e); std::lock_guard g(s.m); s.bad = true; s.c.notify_all(); }};
    AMediaCodec_setAsyncNotifyCallback(c, cb, &s);
    bool ok = AMediaCodec_configure(c, o, window, nullptr, 0) == AMEDIA_OK && AMediaCodec_start(c) == AMEDIA_OK;
    AMediaFormat_delete(o);
    std::vector<int64_t> given(at.size()), done(at.size());
    std::atomic<int> out{0};
    std::thread drain([&] {
        setpriority(PRIO_PROCESS, 0, -8);
        std::unique_lock g(s.m);
        while (ok) {
            s.c.wait(g, [&] { return s.stop || !s.ready.empty(); });
            if (s.ready.empty()) return;
            auto [i, n] = s.ready.front(); s.ready.pop_front();
            g.unlock();
            if (n >= 0 && n < int(done.size())) done[n] = now();
            AMediaCodec_releaseOutputBufferAtTime(c, i, now());
            out++;
            g.lock();
        }
    });
    int64_t began = now();
    for (size_t n = 0; ok && n < at.size(); n++) {
        int64_t due = began + (fps ? int64_t(n) * 1000000000LL / fps : 0), left = due - now();
        if (left > 0) { timespec t{0, long(left)}; if (left > 999999999) t = {1, 0}; nanosleep(&t, nullptr); }
        int i;
        { std::unique_lock g(s.m); if (!s.c.wait_for(g, std::chrono::seconds(1), [&] { return !s.free.empty() || s.bad; }) || s.bad) { ok = false; break; } i = s.free.front(); s.free.pop_front(); }
        size_t cap; uint8_t* p = AMediaCodec_getInputBuffer(c, i, &cap);
        if (!p || cap < at[n].second) { ok = false; break; }
        memcpy(p, &b[at[n].first], at[n].second);
        given[n] = now();
        AMediaCodec_queueInputBuffer(c, i, 0, at[n].second, n, 0);
    }
    usleep(150000);
    { std::lock_guard g(s.m); s.stop = true; s.c.notify_all(); }
    drain.join();
    AMediaCodec_stop(c); AMediaCodec_delete(c); AImageReader_delete(reader);
    std::vector<int> t;
    // The first half second is the start of the clip, and the chip still speeds up.
    for (size_t n = 60; n < at.size(); n++) if (done[n]) t.push_back(int((done[n] - given[n]) / 1000));
    std::sort(t.begin(), t.end());
    std::string clip = path; clip = clip.substr(clip.rfind('/') + 1); clip = clip.substr(0, clip.rfind('.'));
    if (!ok || t.size() < 20) { printf("{\"clip\":\"%s\",\"error\":\"%d of %zu pictures\"}\n", clip.c_str(), out.load(), at.size()); return; }
    auto p = [&](double q) { return t[std::min(t.size() - 1, size_t(t.size() * q))]; };
    printf("{\"clip\":\"%s\",\"decoder\":\"%s\",\"size\":\"%dx%d\",\"fps\":%d,\"pictures\":%d,\"of\":%zu,\"per_second\":%.1f,\"decode_us\":{\"p50\":%d,\"p90\":%d,\"p95\":%d,\"p99\":%d,\"max\":%d}}\n",
        clip.c_str(), name, w, h, fps, out.load(), at.size(), (at.size() - 61) * 1e9 / double(done.back() - done[60]), p(.5), p(.9), p(.95), p(.99), t.back());
    fflush(stdout);
}
int main(int n, char** v) {
    for (int r = 0; r < atoi(v[1]); r++) for (int i = 3; i + 4 < n; i += 5) run(v[i], v[i + 1], atoi(v[i + 2]), atoi(v[i + 3]), v[i + 4], atoi(v[2]));
}
