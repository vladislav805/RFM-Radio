package com.vlad805.fmradio.diagnostics;

import android.content.Context;
import android.os.Build;
import android.text.TextUtils;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.BuildConfig;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.audio.AudioSelection;

import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;
import java.util.TimeZone;
import java.util.UUID;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

public final class DiagnosticLogExporter {
    private static final String DIRECTORY = "diagnostics";
    private static final long ROOT_COMMAND_TIMEOUT_MS = 15000L;

    private DiagnosticLogExporter() {}

    public static File captureFile(final Context context, final String requestId) {
        return new File(diagnosticsDirectory(context), "capture-" + safeId(requestId) + ".log");
    }

    public static File captureCurrentLogcat(final Context context, final String requestId) throws IOException {
        final File destination = captureFile(context, requestId);
        ensureDirectory(destination.getParentFile());

        Process process = null;
        Thread outputReader = null;
        final IOException[] readError = new IOException[1];

        try {
            process = new ProcessBuilder("su").redirectErrorStream(true).start();
            final Process runningProcess = process;
            outputReader = new Thread(() -> {
                try (
                    InputStream input = runningProcess.getInputStream();
                    OutputStream output = new FileOutputStream(destination)
                ) {
                    final byte[] buffer = new byte[8192];
                    int read;

                    while ((read = input.read(buffer)) != -1) {
                        output.write(buffer, 0, read);
                    }
                } catch (final IOException e) {
                    readError[0] = e;
                }
            }, "DiagnosticLogcatSnapshot");
            outputReader.setDaemon(true);
            outputReader.start();

            try (DataOutputStream input = new DataOutputStream(process.getOutputStream())) {
                input.write(("logcat -d" + DiagnosticLogCollector.LOGCAT_ARGS + "\nexit\n")
                        .getBytes(StandardCharsets.UTF_8));
                input.flush();
            }

            final long deadline = System.currentTimeMillis() + ROOT_COMMAND_TIMEOUT_MS;

            while (System.currentTimeMillis() < deadline) {
                try {
                    final int exitCode = process.exitValue();

                    if (exitCode != 0) {
                        throw new IOException("logcat exited with code " + exitCode);
                    }

                    join(outputReader);

                    if (readError[0] != null) {
                        throw readError[0];
                    }

                    return destination;
                } catch (final IllegalThreadStateException ignored) {
                    try {
                        Thread.sleep(50L);
                    } catch (final InterruptedException e) {
                        Thread.currentThread().interrupt();
                        throw new IOException("Interrupted while collecting logcat", e);
                    }
                }
            }

            throw new IOException("Timed out while collecting logcat");
        } finally {
            if (process != null) {
                process.destroy();
            }
        }
    }

    public static void cleanupTemporaryCaptures(final Context context) {
        final File[] files = diagnosticsDirectory(context)
                .listFiles((dir, name) -> name.startsWith("capture-") && name.endsWith(".log"));

        if (files == null) {
            return;
        }

        for (final File file : files) {
            file.delete();
        }
    }

    @NonNull
    public static String defaultArchiveName() {
        final String timestamp = new SimpleDateFormat("yyyyMMdd-HHmmss-SSS", Locale.US).format(new Date());
        return "rfm-diagnostics-" + timestamp + ".zip";
    }

    public static void exportArchiveToStream(
            @NonNull final Context context,
            @Nullable final DiagnosticLogCollector collector,
            @NonNull final OutputStream destination
    ) throws IOException {
        cleanupTemporaryCaptures(context);

        if (collector != null && collector.hasData()) {
            writeArchiveFromCollector(context, collector, destination);
            return;
        }

        final File snapshot = captureCurrentLogcat(context, UUID.randomUUID().toString());

        try {
            writeArchiveFromFile(context, snapshot, destination);
        } finally {
            snapshot.delete();
        }
    }

    @NonNull
    public static File exportArchive(
            @NonNull final Context context,
            @Nullable final DiagnosticLogCollector collector
    ) throws IOException {
        cleanupTemporaryCaptures(context);

        if (collector != null && collector.hasData()) {
            return createArchiveFromCollector(context, collector);
        }

        final File snapshot = captureCurrentLogcat(context, UUID.randomUUID().toString());

        try {
            return createArchive(context, snapshot);
        } finally {
            snapshot.delete();
        }
    }

    public static File createArchiveFromCollector(
            @NonNull final Context context,
            @NonNull final DiagnosticLogCollector collector
    ) throws IOException {
        final File directory = diagnosticsDirectory(context);
        ensureDirectory(directory);
        removeOldArchives(directory);

        final File archive = new File(directory, defaultArchiveName());
        boolean complete = false;

        try (FileOutputStream output = new FileOutputStream(archive)) {
            writeArchiveFromCollector(context, collector, output);
            complete = true;
        } finally {
            if (!complete) {
                archive.delete();
            }
        }

        return archive;
    }

    public static File createArchive(final Context context, final File logFile) throws IOException {
        final File directory = diagnosticsDirectory(context);
        ensureDirectory(directory);
        removeOldArchives(directory);

        final File archive = new File(directory, defaultArchiveName());
        boolean complete = false;

        try (FileOutputStream output = new FileOutputStream(archive)) {
            writeArchiveFromFile(context, logFile, output);
            complete = true;
        } finally {
            if (!complete) {
                archive.delete();
            }
        }

        return archive;
    }

    private static void writeArchiveFromCollector(
            @NonNull final Context context,
            @NonNull final DiagnosticLogCollector collector,
            @NonNull final OutputStream output
    ) throws IOException {
        try (ZipOutputStream zip = new ZipOutputStream(output)) {
            putText(zip, "metadata.txt", buildMetadata(context, "ring_buffer"));
            zip.putNextEntry(new ZipEntry("fm-log.txt"));
            collector.writeTo(zip);
            zip.closeEntry();
        }
    }

    private static void writeArchiveFromFile(
            @NonNull final Context context,
            @NonNull final File logFile,
            @NonNull final OutputStream output
    ) throws IOException {
        try (ZipOutputStream zip = new ZipOutputStream(output)) {
            putText(zip, "metadata.txt", buildMetadata(context, "logcat_snapshot"));
            putFile(zip, "fm-log.txt", logFile);
        }
    }

    private static String buildMetadata(final Context context, final String logSource) {
        final Storage storage = Storage.get(context);
        final TunerDriver driver = TunerDriverDetector.getTunerDriver(context);
        final SimpleDateFormat dateFormat = new SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS Z", Locale.US);
        dateFormat.setTimeZone(TimeZone.getDefault());
        return "created=" + dateFormat.format(new Date()) + '\n'
                + "log_source=" + logSource + '\n'
                + "app_version=" + BuildConfig.VERSION_NAME + '\n'
                + "app_build=" + BuildConfig.VERSION_CODE + '\n'
                + "build_type=" + BuildConfig.BUILD_TYPE + '\n'
                + "manufacturer=" + Build.MANUFACTURER + '\n'
                + "model=" + Build.MODEL + '\n'
                + "device=" + Build.DEVICE + '\n'
                + "product=" + Build.PRODUCT + '\n'
                + "hardware=" + Build.HARDWARE + '\n'
                + "abi=" + TextUtils.join(",", Build.SUPPORTED_ABIS) + '\n'
                + "android=" + Build.VERSION.RELEASE + '\n'
                + "sdk=" + Build.VERSION.SDK_INT + '\n'
                + "fingerprint=" + Build.FINGERPRINT + '\n'
                + "tuner_driver=" + driver + '\n'
                + "audio_path=" + AudioSelection.resolve(driver).path() + '\n'
                + "frequency_khz=" + storage.getLastFrequency() + '\n'
                + "region=" + storage.getRegion() + '\n'
                + "spacing=" + storage.getSpacing() + '\n'
                + "antenna=" + storage.getAntenna() + '\n'
                + "stereo=" + storage.isStereoEnabled() + '\n'
                + "soft_mute=" + storage.isSoftMuteEnabled() + '\n'
                + "notch_filter=" + storage.getNotchFilter() + '\n'
                + "signal_threshold=" + storage.getSignalThreshold() + '\n'
                + "low_power_mode=" + storage.isLowPowerMode() + '\n'
                + "auto_af=" + storage.isAutoAfEnabled() + '\n'
                + "recording_disable_auto_af=" + storage.isRecordingDisableAutoAfEnabled() + '\n'
                + "recording_format=" + storage.getRecordingFormat().getPreferenceValue() + '\n'
                + "recording_bitrate_kbps=" + storage.getRecordingBitrateKbps(storage.getRecordingFormat()) + '\n'
                + "recording_channels=" + storage.getRecordingChannels() + '\n'
                + "recording_pre_roll_seconds=" + storage.getRecordingPreRollSeconds() + '\n'
                + "note=The beginning of fm-log.txt may be a partial line when the RAM ring buffer has wrapped.\n";
    }

    private static void putText(final ZipOutputStream zip, final String name, final String text) throws IOException {
        zip.putNextEntry(new ZipEntry(name));
        zip.write(text.getBytes(StandardCharsets.UTF_8));
        zip.closeEntry();
    }

    private static void putFile(final ZipOutputStream zip, final String name, final File file) throws IOException {
        zip.putNextEntry(new ZipEntry(name));

        try (FileInputStream input = new FileInputStream(file)) {
            final byte[] buffer = new byte[8192];
            int read;

            while ((read = input.read(buffer)) != -1) {
                zip.write(buffer, 0, read);
            }
        }

        zip.closeEntry();
    }

    private static File diagnosticsDirectory(final Context context) {
        return new File(context.getCacheDir(), DIRECTORY);
    }

    private static void ensureDirectory(final File directory) throws IOException {
        if (directory == null || (!directory.isDirectory() && !directory.mkdirs())) {
            throw new IOException("Cannot create diagnostics cache directory");
        }
    }

    private static String safeId(final String requestId) {
        return requestId == null ? "unknown" : requestId.replaceAll("[^a-zA-Z0-9-]", "");
    }

    private static void join(final Thread thread) throws IOException {
        if (thread == null) {
            return;
        }

        try {
            thread.join(5000L);

            if (thread.isAlive()) {
                throw new IOException("Timed out while reading logcat output");
            }
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IOException("Interrupted while collecting logcat", e);
        }
    }

    private static void removeOldArchives(final File directory) {
        final File[] files = directory.listFiles((dir, name) -> name.startsWith("rfm-diagnostics-") && name.endsWith(".zip"));

        if (files == null) {
            return;
        }

        for (final File file : files) {
            file.delete();
        }
    }
}
