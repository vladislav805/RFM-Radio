package com.vlad805.fmradio.service.recording;

import androidx.annotation.NonNull;

import com.vlad805.fmradio.enums.RecordingFormat;

/**
 * Pure encoding helpers for stereo-to-mono PCM downmixing and per-minute file size estimation.
 */
public final class RecordingEncoding {
    private RecordingEncoding() {}

    /**
     * Averages interleaved 16-bit stereo PCM frames into mono samples without 16-bit overflow.
     */
    @NonNull
    public static short[] downmixStereoToMono(@NonNull final short[] stereoPcm, final int length) {
        final int frames = Math.max(0, length) / 2;
        final short[] mono = new short[frames];

        for (int i = 0; i < frames; i++) {
            final int left = stereoPcm[2 * i];
            final int right = stereoPcm[2 * i + 1];
            mono[i] = (short) ((left + right) >> 1);
        }

        return mono;
    }

    /**
     * Estimates recording output size in bytes for one minute (60 seconds).
     */
    public static long estimateBytesPerMinute(
            @NonNull final RecordingFormat format,
            final int bitrateKbps,
            final int channels,
            final int sampleRateHz
    ) {
        final int safeChannels = channels == 1 ? 1 : 2;
        final int safeSampleRate = Math.max(8000, sampleRateHz);

        if (format == RecordingFormat.WAV) {
            return (long) safeSampleRate * safeChannels * 2L * 60L;
        }

        final int safeBitrateKbps = Math.max(8, bitrateKbps);
        return (safeBitrateKbps * 1000L / 8L) * 60L;
    }

    /**
     * Estimates RAM usage in bytes of the stereo 16-bit PCM pre-roll ring buffer.
     */
    public static long estimatePreRollRamBytes(final int preRollSeconds, final int sampleRateHz) {
        if (preRollSeconds <= 0) {
            return 0L;
        }

        final int safeSampleRate = Math.max(8000, sampleRateHz);
        // Stereo 16-bit PCM = 2 channels * 2 bytes per sample = 4 bytes per frame.
        return (long) safeSampleRate * 4L * preRollSeconds;
    }
}
