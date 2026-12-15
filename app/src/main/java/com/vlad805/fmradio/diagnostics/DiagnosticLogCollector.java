package com.vlad805.fmradio.diagnostics;

import android.util.Log;

import java.io.BufferedReader;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

public final class DiagnosticLogCollector {
    private static final String TAG = "rfm/diag";
    private static final String PID_PREFIX = "RFM_DIAGNOSTIC_LOGCAT_PID=";
    private static final int BUFFER_CAPACITY = 16 * 1024 * 1024;
    static final String LOGCAT_ARGS = " -v threadtime "
            + "-b main -b system -b radio -b crash "
            + "'fmbin:V' 'rfm/service:V' 'rfm/native:V' 'rfm/audio:V' "
            + "'rfm/record:V' 'rfm/diag:V' 'rfm/shell:V' 'rfm/app:V' "
            + "'radio_helium:V' 'fm_hci:V' "
            + "'vendor.qti.hardware.fm@1.0-FmHci:V' "
            + "'vendor.qti.hardware.fm-service:V' "
            + "'AudioFlinger:W' 'APM_AudioPolicyManager:W' "
            + "'AndroidRuntime:E' 'DEBUG:F' 'libc:F' '*:S'";

    private final ByteRingBuffer buffer = new ByteRingBuffer(BUFFER_CAPACITY);
    private final Object processLock = new Object();
    private volatile boolean stopped;
    private Process process;
    private Thread readerThread;
    private volatile int rootLogcatPid = -1;

    public void start() {
        synchronized (processLock) {
            if (readerThread != null) {
                return;
            }

            stopped = false;
            readerThread = new Thread(this::collect, "DiagnosticLogcat");
            readerThread.setDaemon(true);
            readerThread.start();
        }
    }

    public void stop() {
        final int pid;

        synchronized (processLock) {
            stopped = true;
            pid = rootLogcatPid;
            rootLogcatPid = -1;

            if (process != null) {
                process.destroy();
                process = null;
            }

            if (readerThread != null) {
                readerThread.interrupt();
                readerThread = null;
            }
        }

        if (pid > 0) {
            killRootProcessAsync(pid);
        }
    }

    public boolean hasData() {
        return buffer.size() > 0;
    }

    public int getBufferedBytes() {
        return buffer.size();
    }

    public void writeTo(final OutputStream output) throws IOException {
        if (buffer.size() == 0) {
            throw new IOException("No diagnostic log has been collected");
        }

        buffer.writeTo(output);
    }

    public void dumpTo(final File destination) throws IOException {
        if (buffer.size() == 0) {
            throw new IOException("No diagnostic log has been collected");
        }

        final File parent = destination.getParentFile();

        if (parent == null || (!parent.isDirectory() && !parent.mkdirs())) {
            throw new IOException("Cannot create diagnostics cache directory");
        }

        try (OutputStream output = new FileOutputStream(destination)) {
            buffer.writeTo(output);
        }
    }

    private void collect() {
        appendMarker("collector starting");
        Process runningProcess = null;

        try {
            runningProcess = new ProcessBuilder("su").redirectErrorStream(true).start();

            synchronized (processLock) {
                if (stopped) {
                    runningProcess.destroy();
                    return;
                }

                process = runningProcess;
            }

            try (OutputStream commandInput = runningProcess.getOutputStream()) {
                commandInput.write(("echo " + PID_PREFIX + "$$; exec logcat -T 1" + LOGCAT_ARGS + "\n")
                        .getBytes(StandardCharsets.UTF_8));
                commandInput.flush();
            }

            try (
                BufferedReader input = new BufferedReader(
                        new InputStreamReader(runningProcess.getInputStream(), StandardCharsets.UTF_8)
                )
            ) {
                String line;

                while (!stopped && (line = input.readLine()) != null) {
                    if (line.startsWith(PID_PREFIX)) {
                        try {
                            publishRootPid(Integer.parseInt(line.substring(PID_PREFIX.length())));
                        } catch (final NumberFormatException ignored) {
                            appendLine(line);
                        }
                    } else {
                        appendLine(line);
                    }
                }
            }

            if (!stopped) {
                appendMarker("collector exited with code " + runningProcess.waitFor());
            }
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (final IOException | SecurityException e) {
            if (!stopped) {
                appendMarker("collector failed: " + e);
                Log.e(TAG, "Failed to collect diagnostic log", e);
            }
        } finally {
            synchronized (processLock) {
                if (process == runningProcess) {
                    process = null;
                }

                if (readerThread == Thread.currentThread()) {
                    readerThread = null;
                }

                rootLogcatPid = -1;
            }

            if (runningProcess != null) {
                runningProcess.destroy();
            }
        }
    }

    private void appendLine(final String line) {
        final byte[] bytes = (line + '\n').getBytes(StandardCharsets.UTF_8);
        buffer.append(bytes, 0, bytes.length);
    }

    private void publishRootPid(final int pid) {
        synchronized (processLock) {
            if (!stopped) {
                rootLogcatPid = pid;
                return;
            }
        }

        killRootProcessAsync(pid);
    }

    private static void killRootProcessAsync(final int pid) {
        final Thread killer = new Thread(() -> killRootProcess(pid), "DiagnosticLogcatStop");
        killer.setDaemon(true);
        killer.start();
    }

    private static void killRootProcess(final int pid) {
        Process killer = null;

        try {
            killer = new ProcessBuilder("su").redirectErrorStream(true).start();

            try (DataOutputStream input = new DataOutputStream(killer.getOutputStream())) {
                input.writeBytes("kill " + pid + " >/dev/null 2>&1\nexit\n");
                input.flush();
            }

            final long deadline = System.currentTimeMillis() + 5000L;

            while (System.currentTimeMillis() < deadline) {
                try {
                    killer.exitValue();
                    return;
                } catch (final IllegalThreadStateException ignored) {
                    Thread.sleep(50L);
                }
            }
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (final IOException | SecurityException e) {
            Log.w(TAG, "Failed to stop root logcat process " + pid, e);
        } finally {
            if (killer != null) {
                killer.destroy();
            }
        }
    }

    private void appendMarker(final String message) {
        final String line = String.format("\n--- RFM diagnostics: %s ---\n", message);
        final byte[] bytes = line.getBytes(StandardCharsets.UTF_8);
        buffer.append(bytes, 0, bytes.length);
    }
}
