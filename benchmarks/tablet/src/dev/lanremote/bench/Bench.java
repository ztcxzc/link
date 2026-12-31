// SPDX-FileCopyrightText: 2026 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

package dev.lanremote.bench;

import android.app.Activity;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.net.wifi.WifiManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PowerManager;
import android.os.Process;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowManager;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.PrintWriter;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.channels.DatagramChannel;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Scanner;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.locks.LockSupport;

/**
 * Temporary measurement app. With files/jobs.txt present it runs decoder jobs and writes
 * files/result.txt; without it, it answers the LAN benchmark on UDP 52790 / TCP 52791.
 *
 * Job line: codec mime width height fps file operatingRate lowLatency(0/1/2) mode(paced|flat)
 * Stream file: repeated [int32 little-endian length][Annex B access unit]
 */
public class Bench extends Activity implements SurfaceHolder.Callback {
    static final int UDP = 52790, TCP = 52791;
    volatile Surface surface;
    volatile boolean alive = true;
    boolean started;
    WifiManager.WifiLock lock;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        WindowManager.LayoutParams lp = getWindow().getAttributes();
        lp.preferredDisplayModeId = 0;
        for (android.view.Display.Mode m : getDisplay().getSupportedModes())
            if (Math.round(m.getRefreshRate()) == 120) lp.preferredDisplayModeId = m.getModeId();
        getWindow().setAttributes(lp);
        SurfaceView v = new SurfaceView(this);
        v.getHolder().addCallback(this);
        setContentView(v);
    }
    @Override public void surfaceCreated(SurfaceHolder h) { }
    @Override public void surfaceDestroyed(SurfaceHolder h) { surface = null; }
    @Override public void surfaceChanged(SurfaceHolder h, int f, int w, int ht) {
        surface = h.getSurface();
        surface.setFrameRate(120f, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE);
        if (started) return;
        started = true;
        File jobs = new File(getExternalFilesDir(null), "jobs.txt");
        if (jobs.exists()) new Thread(() -> runJobs(jobs)).start();
        else { new Thread(this::udpServer).start(); new Thread(this::tcpServer).start(); }
    }
    @Override protected void onDestroy() { alive = false; setLock(0); super.onDestroy(); Process.killProcess(Process.myPid()); }

    // ------------------------------------------------------------ decoder

    static double pct(double[] s, double p) { return s.length == 0 ? -1 : s[(int) Math.min(s.length - 1, Math.round(p * (s.length - 1)))]; }
    static String stats(List<Double> l) {
        double[] a = new double[l.size()];
        for (int i = 0; i < a.length; i++) a[i] = l.get(i);
        Arrays.sort(a);
        return String.format(Locale.US, "%7.2f %7.2f %7.2f %7.2f %7.2f", pct(a, 0), pct(a, .5), pct(a, .95), pct(a, .99), pct(a, 1));
    }

    void runJobs(File jobs) {
        File dir = jobs.getParentFile();
        try (PrintWriter out = new PrintWriter(new File(dir, "result.txt")); Scanner sc = new Scanner(jobs)) {
            Thread.sleep(1500); // let the display settle in its 120 Hz mode
            PowerManager pm = getSystemService(PowerManager.class);
            out.printf(Locale.US, "display %.1f Hz, thermal status %d%n", getDisplay().getRefreshRate(), pm.getCurrentThermalStatus());
            out.println("columns: min p50 p95 p99 max, in ms");
            while (sc.hasNextLine() && alive) {
                String[] j = sc.nextLine().trim().split("\\s+");
                if (j.length < 9) continue;
                try { decode(dir, j, out); } catch (Throwable t) { out.println(String.join(" ", j) + "\n  FAILED " + t); }
                out.flush();
                Thread.sleep(400);
            }
            out.printf("thermal status at end %d%n", pm.getCurrentThermalStatus());
            out.println("DONE");
        } catch (Exception e) { throw new RuntimeException(e); }
        runOnUiThread(this::finish);
    }

    void decode(File dir, String[] j, PrintWriter out) throws Exception {
        final int w = Integer.parseInt(j[2]), h = Integer.parseInt(j[3]), fps = Integer.parseInt(j[4]);
        final boolean paced = j[8].equals("paced");
        List<byte[]> aus = new ArrayList<>();
        try (DataInputStream in = new DataInputStream(new java.io.BufferedInputStream(new FileInputStream(new File(dir, j[5])), 1 << 20))) {
            while (in.available() > 0) { byte[] a = new byte[Integer.reverseBytes(in.readInt())]; in.readFully(a); aus.add(a); }
        }
        final int n = aus.size();
        final long[] due = new long[n], queued = new long[n], ready = new long[n], shown = new long[n];
        final AtomicInteger outCount = new AtomicInteger();
        final LinkedBlockingQueue<Integer> inputs = new LinkedBlockingQueue<>();
        final String[] error = {null};
        HandlerThread ht = new HandlerThread("codec", Process.THREAD_PRIORITY_URGENT_DISPLAY), rt = new HandlerThread("render");
        ht.start(); rt.start();

        MediaFormat f = MediaFormat.createVideoFormat(j[1], w, h);
        f.setInteger(MediaFormat.KEY_PRIORITY, 0);
        int rate = Integer.parseInt(j[6]);
        if (rate > 0) f.setInteger(MediaFormat.KEY_OPERATING_RATE, rate);
        if (!j[7].equals("0")) f.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
        if (j[7].equals("2")) { // Qualcomm's own switches on top of the standard one
            f.setInteger("vendor.qti-ext-dec-low-latency.enable", 1);
            f.setInteger("vendor.qti-ext-dec-picture-order.enable", 1);
        }
        f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4 << 20);
        MediaCodec c = MediaCodec.createByCodecName(j[0]);
        c.setCallback(new MediaCodec.Callback() {
            @Override public void onInputBufferAvailable(MediaCodec m, int i) { inputs.add(i); }
            @Override public void onOutputBufferAvailable(MediaCodec m, int i, MediaCodec.BufferInfo bi) {
                long t = System.nanoTime();
                int id = (int) (bi.presentationTimeUs / 1000);
                if (id >= 0 && id < n) ready[id] = t;
                // Passing "now" makes it the frame's desired present time, which SurfaceFlinger reports
                // next to the actual one (see display.sh). OnFrameRenderedListener is no use here: this
                // tablet's firmware returns the frame's own timestamp instead of the display time.
                if (paced) m.releaseOutputBuffer(i, t); else m.releaseOutputBuffer(i, false);
                outCount.incrementAndGet();
            }
            @Override public void onError(MediaCodec m, MediaCodec.CodecException e) { error[0] = e.getDiagnosticInfo(); }
            @Override public void onOutputFormatChanged(MediaCodec m, MediaFormat g) { }
        }, new Handler(ht.getLooper()));
        c.configure(f, surface, null, 0);
        c.setOnFrameRenderedListener((m, pts, ns) -> { int id = (int) (pts / 1000); if (id >= 0 && id < n) shown[id] = System.nanoTime(); }, new Handler(rt.getLooper()));
        c.start();
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY);
        long start = System.nanoTime() + 50_000_000L, gap = 1_000_000_000L / fps;
        int fed = 0;
        for (int i = 0; i < n && error[0] == null; i++) {
            due[i] = paced ? start + i * gap : System.nanoTime();
            for (long left; (left = due[i] - System.nanoTime()) > 0; ) if (left > 300_000) LockSupport.parkNanos(left - 200_000);
            Integer idx = inputs.poll(2, TimeUnit.SECONDS);
            if (idx == null) { error[0] = "no input buffer for 2 s"; break; }
            ByteBuffer bb = c.getInputBuffer(idx);
            bb.clear(); bb.put(aus.get(i));
            queued[i] = System.nanoTime();
            c.queueInputBuffer(idx, 0, aus.get(i).length, i * 1000L, 0);
            fed++;
        }
        for (int k = 0; k < 100 && outCount.get() < fed && error[0] == null; k++) Thread.sleep(10);
        Thread.sleep(100);
        c.stop(); c.release(); ht.quitSafely(); rt.quitSafely();

        // The first 30 frames cover decoder start-up and clock ramping; they are reported separately.
        List<Double> lat = new ArrayList<>(), dec = new ArrayList<>();
        int late = 0, rendered = 0; long bytes = 0, first = 0, last = 0;
        for (int i = 0; i < n; i++) {
            bytes += aus.get(i).length;
            if (shown[i] != 0) rendered++;
            if (ready[i] == 0) continue;
            if (i < 30) { first = ready[i]; continue; }
            last = ready[i];
            double l = (ready[i] - due[i]) / 1e6;
            lat.add(l); dec.add((ready[i] - queued[i]) / 1e6);
            if (l > 1000.0 / fps) late++;
        }
        out.printf(Locale.US, "%n%s %dx%d %s %s oprate=%d ll=%s, stream %.1f Mbps at %d fps%n", j[0], w, h, paced ? "@" + fps : "flat out", j[5], rate, j[7],
                bytes * 8.0 * fps / n / 1e6, fps);
        if (error[0] != null) out.println("  ERROR " + error[0]);
        double thr = lat.isEmpty() ? 0 : lat.size() * 1e9 / (last - first);
        out.printf(Locale.US, "  display %.0f Hz, fed %d, decoded %d, rendered callbacks %d, output rate %.1f fps, first frame %.1f ms%n",
                getDisplay().getMode().getRefreshRate(), fed, outCount.get(), rendered, thr,
                ready[0] == 0 ? -1 : (ready[0] - queued[0]) / 1e6);
        if (paced) {
            out.println("  due -> decoded      " + stats(lat) + "   over one frame interval: " + late);
            out.println("  queued -> decoded   " + stats(dec));
        }
    }

    // ------------------------------------------------------------ network

    synchronized void setLock(int mode) {
        if (lock != null) { lock.release(); lock = null; }
        if (mode == 0) return;
        lock = getSystemService(WifiManager.class).createWifiLock(
                mode == 2 ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY : WifiManager.WIFI_MODE_FULL_HIGH_PERF, "lanremote-bench");
        lock.setReferenceCounted(false);
        lock.acquire();
    }

    /** type 0 echo; 1 video packet [1:type][2:count u16][4:frame i32]; 2 counters; 3 Wi-Fi lock mode in byte 1. */
    void udpServer() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY);
        try (DatagramChannel ch = DatagramChannel.open()) {
            ch.setOption(java.net.StandardSocketOptions.SO_RCVBUF, 4 << 20);
            ch.bind(new InetSocketAddress(UDP));
            ByteBuffer b = ByteBuffer.allocateDirect(2048).order(ByteOrder.LITTLE_ENDIAN);
            int[] have = new int[4096], frameOf = new int[4096];
            Arrays.fill(frameOf, -1);
            int packets = 0;
            while (alive) {
                b.clear();
                InetSocketAddress from = (InetSocketAddress) ch.receive(b);
                b.flip();
                switch (b.get(0)) {
                    case 0: ch.send(b, from); break;
                    case 1: {
                        packets++;
                        int count = b.getShort(2) & 0xffff, frame = b.getInt(4), s = frame & 4095;
                        if (frameOf[s] != frame) { frameOf[s] = frame; have[s] = 0; }
                        if (++have[s] == count) { b.limit(16); ch.send(b, from); }
                        break;
                    }
                    case 2: b.clear(); b.put(0, (byte) 2).putInt(4, packets).limit(8); ch.send(b, from);
                        packets = 0; Arrays.fill(frameOf, -1); break;
                    case 3: setLock(b.get(1)); ch.send(b, from); break;
                    default:
                }
            }
        } catch (Exception e) { android.util.Log.e("bench", "udp", e); }
    }

    /** First byte 'D': client sends until it half-closes, we answer with the byte count. 'U': we send for 5 s. */
    void tcpServer() {
        try (ServerSocket ss = new ServerSocket(TCP)) {
            byte[] buf = new byte[1 << 17];
            while (alive) try (Socket s = ss.accept()) {
                InputStream in = s.getInputStream();
                if (in.read() == 'D') {
                    long total = 0;
                    for (int n; (n = in.read(buf)) > 0; ) total += n;
                    new DataOutputStream(s.getOutputStream()).writeLong(Long.reverseBytes(total));
                } else for (long end = System.nanoTime() + 5_000_000_000L; System.nanoTime() < end; ) s.getOutputStream().write(buf);
            } catch (java.io.IOException e) { android.util.Log.w("bench", "tcp", e); }
        } catch (Exception e) { android.util.Log.e("bench", "tcp", e); }
    }
}
