package com.vlad805.fmradio.view;

import com.vlad805.fmradio.controller.RadioState;

import org.junit.Test;

import java.util.List;

import static org.junit.Assert.assertEquals;

public class SignalHistoryBufferTest {
    @Test
    public void keepsBoundedHistoryAndResetsOnFrequencyChange() {
        final SignalHistoryBuffer buffer = new SignalHistoryBuffer(3);

        buffer.record(103400, RadioState.RMSSI_UNKNOWN, 10, false, 1000L);
        buffer.record(103400, RadioState.RMSSI_UNKNOWN, 15, true, 3000L);
        buffer.record(103400, RadioState.RMSSI_UNKNOWN, 12, false, 5000L);
        buffer.record(103400, RadioState.RMSSI_UNKNOWN, 18, true, 7000L);

        assertEquals(3, buffer.size());
        assertEquals(12, buffer.getMinSinr());
        assertEquals(18, buffer.getMaxSinr());
        assertEquals(RadioState.RMSSI_UNKNOWN, buffer.getMinRmssi());

        // Switching frequency resets history cleanly.
        buffer.record(106300, -78, RadioState.SINR_UNKNOWN, false, 9000L);
        final List<SignalHistoryBuffer.Sample> samples = buffer.snapshot();

        assertEquals(1, samples.size());
        assertEquals(106300, buffer.getFrequencyKhz());
        assertEquals(-78, buffer.getMinRmssi());
        assertEquals(-78, buffer.getMaxRmssi());
        assertEquals(RadioState.SINR_UNKNOWN, buffer.getMinSinr());
    }

    @Test
    public void ignoresCompletelyUnknownSamples() {
        final SignalHistoryBuffer buffer = new SignalHistoryBuffer(10);

        buffer.record(103400, RadioState.RMSSI_UNKNOWN, RadioState.SINR_UNKNOWN, false, 1000L);

        assertEquals(0, buffer.size());
    }

    @Test
    public void normalizesValuesWithinBounds() {
        assertEquals(0f, SignalGraphView.normalize(-20, -10, 25), 0.0001f);
        assertEquals(1f, SignalGraphView.normalize(30, -10, 25), 0.0001f);
        assertEquals(0.5f, SignalGraphView.normalize(0, -10, 10), 0.0001f);
    }

    @Test
    public void formatsRelativeTimeAxisLabels() {
        assertEquals("0s", SignalGraphView.formatRelativeAge(0L, "s", "m"));
        assertEquals("-14s", SignalGraphView.formatRelativeAge(14_000L, "s", "m"));
        assertEquals("-1m", SignalGraphView.formatRelativeAge(60_000L, "s", "m"));
        assertEquals("-1m20s", SignalGraphView.formatRelativeAge(80_000L, "s", "m"));
        assertEquals("-2м05с", SignalGraphView.formatRelativeAge(125_000L, "с", "м"));
    }
}
