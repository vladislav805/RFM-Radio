package com.vlad805.fmradio.service.recording;

import com.vlad805.fmradio.enums.RecordingFormat;

import org.junit.Test;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;

public class RecordingEncodingTest {
    @Test
    public void downmixStereoToMonoAveragesWithoutShortOverflow() {
        final short[] stereo = new short[]{
                100, 300,
                Short.MAX_VALUE, Short.MAX_VALUE,
                Short.MIN_VALUE, Short.MIN_VALUE,
                1000, -1000
        };

        final short[] mono = RecordingEncoding.downmixStereoToMono(stereo, stereo.length);

        assertArrayEquals(new short[]{200, Short.MAX_VALUE, Short.MIN_VALUE, 0}, mono);
    }

    @Test
    public void estimateBytesPerMinuteMatchesBitrateAndPcmRates() {
        // 192 kbps = 24,000 B/s = 1,440,000 B/min (86.4 MB/hour SI).
        assertEquals(
                1_440_000L,
                RecordingEncoding.estimateBytesPerMinute(RecordingFormat.MP3, 192, 2, 48000)
        );
        // 96 kbps Opus = 12,000 B/s = 720,000 B/min.
        assertEquals(
                720_000L,
                RecordingEncoding.estimateBytesPerMinute(RecordingFormat.OPUS, 96, 2, 48000)
        );
        // 48 kHz 16-bit stereo WAV = 192,000 B/s = 11,520,000 B/min.
        assertEquals(
                11_520_000L,
                RecordingEncoding.estimateBytesPerMinute(RecordingFormat.WAV, 0, 2, 48000)
        );
        // 48 kHz 16-bit mono WAV = half of stereo = 5,760,000 B/min.
        assertEquals(
                5_760_000L,
                RecordingEncoding.estimateBytesPerMinute(RecordingFormat.WAV, 0, 1, 48000)
        );
        // 44.1 kHz 16-bit stereo WAV = 10,584,000 B/min.
        assertEquals(
                10_584_000L,
                RecordingEncoding.estimateBytesPerMinute(RecordingFormat.WAV, 0, 2, 44100)
        );
    }

    @Test
    public void recordingFormatParsesValidAndFallbackValues() {
        assertEquals(RecordingFormat.MP3, RecordingFormat.fromPreferenceValue("mp3"));
        assertEquals(RecordingFormat.OPUS, RecordingFormat.fromPreferenceValue("OPUS"));
        assertEquals(RecordingFormat.WAV, RecordingFormat.fromPreferenceValue(" wav "));
        assertEquals(RecordingFormat.MP3, RecordingFormat.fromPreferenceValue("unknown"));
        assertEquals(RecordingFormat.MP3, RecordingFormat.fromPreferenceValue(null));
    }

    @Test
    public void estimatePreRollRamBytesMatchesStereo16BitPcm() {
        assertEquals(0L, RecordingEncoding.estimatePreRollRamBytes(0, 48000));
        assertEquals(0L, RecordingEncoding.estimatePreRollRamBytes(-5, 48000));
        assertEquals(960_000L, RecordingEncoding.estimatePreRollRamBytes(5, 48000));
        assertEquals(1_920_000L, RecordingEncoding.estimatePreRollRamBytes(10, 48000));
        assertEquals(2_880_000L, RecordingEncoding.estimatePreRollRamBytes(15, 48000));
        assertEquals(5_760_000L, RecordingEncoding.estimatePreRollRamBytes(30, 48000));
        assertEquals(5_292_000L, RecordingEncoding.estimatePreRollRamBytes(30, 44100));
    }
}
