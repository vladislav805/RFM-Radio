package com.vlad805.fmradio.view;

import androidx.annotation.NonNull;

import com.vlad805.fmradio.controller.RadioState;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;

/**
 * In-memory ring buffer of recent signal quality samples (RSSI / SINR) for the
 * currently tuned frequency. Automatically resets when the frequency changes.
 */
public final class SignalHistoryBuffer {
    public static final int DEFAULT_MAX_SAMPLES = 80;

    public static final class Sample {
        public final long timestampMs;
        public final int rmssi;
        public final int sinr;
        public final boolean stereo;

        public Sample(final long timestampMs, final int rmssi, final int sinr, final boolean stereo) {
            this.timestampMs = timestampMs;
            this.rmssi = rmssi;
            this.sinr = sinr;
            this.stereo = stereo;
        }

        public boolean hasRmssi() {
            return rmssi != RadioState.RMSSI_UNKNOWN;
        }

        public boolean hasSinr() {
            return sinr != RadioState.SINR_UNKNOWN;
        }
    }

    private final int mMaxSamples;
    private final ArrayDeque<Sample> mSamples = new ArrayDeque<>();
    private int mFrequencyKhz = -1;

    public SignalHistoryBuffer() {
        this(DEFAULT_MAX_SAMPLES);
    }

    public SignalHistoryBuffer(final int maxSamples) {
        mMaxSamples = Math.max(2, maxSamples);
    }

    public void record(
            final int frequencyKhz,
            final int rmssi,
            final int sinr,
            final boolean stereo,
            final long timestampMs
    ) {
        if (frequencyKhz > 0 && frequencyKhz != mFrequencyKhz) {
            mSamples.clear();
            mFrequencyKhz = frequencyKhz;
        }

        if (rmssi == RadioState.RMSSI_UNKNOWN && sinr == RadioState.SINR_UNKNOWN) {
            return;
        }

        while (mSamples.size() >= mMaxSamples) {
            mSamples.removeFirst();
        }

        mSamples.addLast(new Sample(timestampMs, rmssi, sinr, stereo));
    }

    public void clear() {
        mSamples.clear();
        mFrequencyKhz = -1;
    }

    public int getFrequencyKhz() {
        return mFrequencyKhz;
    }

    public int size() {
        return mSamples.size();
    }

    @NonNull
    public List<Sample> snapshot() {
        return new ArrayList<>(mSamples);
    }

    public int getMinSinr() {
        int min = Integer.MAX_VALUE;

        for (final Sample s : mSamples) {
            if (s.hasSinr() && s.sinr < min) {
                min = s.sinr;
            }
        }

        return min == Integer.MAX_VALUE ? RadioState.SINR_UNKNOWN : min;
    }

    public int getMaxSinr() {
        int max = Integer.MIN_VALUE;

        for (final Sample s : mSamples) {
            if (s.hasSinr() && s.sinr > max) {
                max = s.sinr;
            }
        }

        return max == Integer.MIN_VALUE ? RadioState.SINR_UNKNOWN : max;
    }

    public int getMinRmssi() {
        int min = Integer.MAX_VALUE;

        for (final Sample s : mSamples) {
            if (s.hasRmssi() && s.rmssi < min) {
                min = s.rmssi;
            }
        }

        return min == Integer.MAX_VALUE ? RadioState.RMSSI_UNKNOWN : min;
    }

    public int getMaxRmssi() {
        int max = Integer.MIN_VALUE;

        for (final Sample s : mSamples) {
            if (s.hasRmssi() && s.rmssi > max) {
                max = s.rmssi;
            }
        }

        return max == Integer.MIN_VALUE ? RadioState.RMSSI_UNKNOWN : max;
    }
}
