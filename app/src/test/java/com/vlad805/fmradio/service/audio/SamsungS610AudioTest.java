package com.vlad805.fmradio.service.audio;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;

import android.media.AudioManager;
import android.media.MediaRecorder;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;

public class SamsungS610AudioTest {
    private static final class PendingRequest {
        final int volume;
        final SamsungS610Audio.HardwareVolumeController.Completion completion;

        PendingRequest(
                final int volume,
                final SamsungS610Audio.HardwareVolumeController.Completion completion
        ) {
            this.volume = volume;
            this.completion = completion;
        }
    }

    @Test
    public void delayedSetVolumeKeepsPreviousAppliedGainUntilConfirmed() {
        final List<PendingRequest> requests = new ArrayList<>();
        final SamsungS610Audio policy = new SamsungS610Audio(
                null,
                (volume, completion) -> requests.add(new PendingRequest(volume, completion))
        );

        policy.applyVolumeIndex(15);
        assertEquals(1, requests.size());
        assertEquals(-1, policy.getAppliedVolume());

        requests.get(0).completion.onApplied(15);
        assertEquals(15, policy.getAppliedVolume());

        policy.applyVolumeIndex(1);
        assertEquals(2, requests.size());
        // Still 15 while set_volume(1) is queued/delayed in native.
        assertEquals(15, policy.getAppliedVolume());

        requests.get(1).completion.onApplied(1);
        assertEquals(1, policy.getAppliedVolume());
    }

    @Test
    public void failedSetVolumePreservesAppliedGainAndAllowsRetryOfSameLevel() {
        final List<PendingRequest> requests = new ArrayList<>();
        final SamsungS610Audio policy = new SamsungS610Audio(
                null,
                (volume, completion) -> requests.add(new PendingRequest(volume, completion))
        );

        policy.applyVolumeIndex(12);
        requests.get(0).completion.onApplied(12);
        assertEquals(12, policy.getAppliedVolume());

        policy.applyVolumeIndex(4);
        assertEquals(2, requests.size());
        requests.get(1).completion.onFailed();
        assertEquals(12, policy.getAppliedVolume());

        // Retry of level 4 must not be suppressed by deduplication after failure.
        policy.applyVolumeIndex(4);
        assertEquals(3, requests.size());
        assertEquals(4, requests.get(2).volume);
        requests.get(2).completion.onApplied(4);
        assertEquals(4, policy.getAppliedVolume());
    }

    @Test
    public void staleCompletionAfterResetDoesNotResurrectAppliedGain() {
        final List<PendingRequest> requests = new ArrayList<>();
        final SamsungS610Audio policy = new SamsungS610Audio(
                null,
                (volume, completion) -> requests.add(new PendingRequest(volume, completion))
        );

        policy.applyVolumeIndex(10);
        assertEquals(1, requests.size());

        policy.resetVolumeState();
        assertEquals(-1, policy.getAppliedVolume());

        // Late onApplied from the pre-reset generation must be ignored.
        requests.get(0).completion.onApplied(10);
        assertEquals(-1, policy.getAppliedVolume());
    }

    @Test
    public void leavesFullVolumeAndMutedBuffersUntouched() {
        final short[] atMax = {1000, -1000, 0};
        SamsungS610Audio.compensateVolume(atMax, atMax.length, 15);
        assertArrayEquals(new short[]{1000, -1000, 0}, atMax);

        final short[] atMute = {500, -500};
        SamsungS610Audio.compensateVolume(atMute, atMute.length, 0);
        assertArrayEquals(new short[]{500, -500}, atMute);

        final short[] atUnknown = {500, -500};
        SamsungS610Audio.compensateVolume(atUnknown, atUnknown.length, -1);
        assertArrayEquals(new short[]{500, -500}, atUnknown);
    }

    @Test
    public void restoresAttenuatedSamplesToFullScaleAndClampsOverflow() {
        // Step 13 has chip gain 1024 (~ -6 dB vs 2047 full scale, factor ~1.999x).
        final short[] buf = {1024, -1024, 20000, -20000};
        SamsungS610Audio.compensateVolume(buf, buf.length, 13);
        assertEquals(2047, buf[0]);
        assertEquals(-2047, buf[1]);
        assertEquals(Short.MAX_VALUE, buf[2]);
        assertEquals(Short.MIN_VALUE, buf[3]);
    }

    @Test
    public void capsCompensationAt64xForLowestNonZeroSteps() {
        // Step 1 has chip gain 16 (2047 / 16 = 127.9x, capped to 64x).
        final short[] buf = {100, -100};
        SamsungS610Audio.compensateVolume(buf, buf.length, 1);
        assertEquals(6400, buf[0]);
        assertEquals(-6400, buf[1]);
    }

    @Test
    public void adjustsStreamVolumeOnlyBySingleStepAndIgnoresUnmuteConstants() {
        assertEquals(8, SamsungS610Audio.computeAdjustedStreamVolume(7, 15, AudioManager.ADJUST_RAISE));
        assertEquals(6, SamsungS610Audio.computeAdjustedStreamVolume(7, 15, AudioManager.ADJUST_LOWER));
        assertEquals(15, SamsungS610Audio.computeAdjustedStreamVolume(15, 15, AudioManager.ADJUST_RAISE));
        assertEquals(0, SamsungS610Audio.computeAdjustedStreamVolume(0, 15, AudioManager.ADJUST_LOWER));

        // ADJUST_UNMUTE (100) and ADJUST_TOGGLE_MUTE (101) must not jump volume to max (15).
        assertEquals(4, SamsungS610Audio.computeAdjustedStreamVolume(4, 15, AudioManager.ADJUST_UNMUTE));
        assertEquals(4, SamsungS610Audio.computeAdjustedStreamVolume(4, 15, AudioManager.ADJUST_TOGGLE_MUTE));
        assertEquals(0, SamsungS610Audio.computeAdjustedStreamVolume(4, 15, AudioManager.ADJUST_MUTE));
    }

    @Test
    public void gainTrackerDefersHigherCompensationUntilBufferedSamplesDrain() {
        final SamsungS610Audio.GainCompensationTracker tracker =
                new SamsungS610Audio.GainCompensationTracker(4096, 15);

        assertEquals(15, tracker.nextEffectiveVolume(15, 1024));

        // Hardware dropped 15 -> 1; buffered samples (4096 shorts) must still use conservative 15 (1x).
        assertEquals(15, tracker.nextEffectiveVolume(1, 2048));
        assertEquals(15, tracker.nextEffectiveVolume(1, 2048));

        // Buffer is now drained; subsequent read uses applied volume 1.
        assertEquals(1, tracker.nextEffectiveVolume(1, 1024));
    }

    @Test
    public void gainTrackerImmediatelyAppliesLowerCompensationWhenHardwareVolumeIncreases() {
        final SamsungS610Audio.GainCompensationTracker tracker =
                new SamsungS610Audio.GainCompensationTracker(4096, 1);

        assertEquals(1, tracker.nextEffectiveVolume(1, 1024));
        assertEquals(15, tracker.nextEffectiveVolume(15, 1024));
    }

    @Test
    public void captureSourcesPreferSamsungFmSourceWithDefaultFallback() {
        final SamsungS610Audio policy = new SamsungS610Audio(null, null);
        assertArrayEquals(new int[]{11, MediaRecorder.AudioSource.DEFAULT}, policy.getCaptureAudioSources());
    }
}
