package com.vlad805.fmradio.service.audio;

import android.media.AudioDeviceInfo;
import android.media.AudioRecord;
import com.vlad805.fmradio.service.fm.RecordError;
import com.vlad805.fmradio.service.recording.PcmFormat;
import org.junit.Test;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

public class RoutingAudioServiceTest {
    @Test public void silenceRequiresMatchingSession() {
        assertFalse(RoutingAudioService.silenced(1329, 1337, true));
        assertFalse(RoutingAudioService.silenced(1329, 1329, false));
        assertTrue(RoutingAudioService.silenced(1329, 1329, true));
    }

    private static final class FakeCaptureCandidate implements RoutingAudioService.CaptureCandidate {
        boolean initialized = true;
        boolean formatMatches = true;
        boolean preferredAccepted = true;
        int recordingState = AudioRecord.RECORDSTATE_RECORDING;
        Integer[] routedSequence = {AudioDeviceInfo.TYPE_FM_TUNER};
        int routedIndex = 0;
        boolean stopped = false;
        boolean released = false;

        @Override
        public boolean isInitialized() {
            return initialized;
        }

        @Override
        public boolean matchesFormat(final PcmFormat format) {
            return formatMatches;
        }

        @Override
        public boolean setPreferredFmDevice() {
            return preferredAccepted;
        }

        @Override
        public void startRecording() {
        }

        @Override
        public int getRecordingState() {
            return recordingState;
        }

        @Override
        public Integer getRoutedDeviceType() {
            if (routedSequence.length == 0) {
                return null;
            }
            final int idx = Math.min(routedIndex++, routedSequence.length - 1);
            return routedSequence[idx];
        }

        @Override
        public void stop() {
            stopped = true;
        }

        @Override
        public void release() {
            released = true;
        }
    }

    @Test
    public void rejectsCandidateWhenPreferredDeviceIsRejectedAndFallsBackToVerifiedSource() {
        final FakeCaptureCandidate rejected = new FakeCaptureCandidate();
        rejected.preferredAccepted = false;
        final FakeCaptureCandidate valid = new FakeCaptureCandidate();
        final List<Integer> attemptedSources = new ArrayList<>();

        final RoutingAudioService.CaptureCandidate selected = RoutingAudioService.selectVerifiedFmCapture(
                new int[]{11, 0},
                PcmFormat.PCM16_STEREO_48000,
                source -> {
                    attemptedSources.add(source);
                    return source == 11 ? rejected : valid;
                },
                100,
                5
        );

        assertEquals(List.of(11, 0), attemptedSources);
        assertTrue(rejected.released);
        assertSame(valid, selected);
        assertFalse(valid.released);
    }

    @Test
    public void rejectsCaptureRoutedToMicrophoneWithoutSilentFallback() {
        final FakeCaptureCandidate micRouted = new FakeCaptureCandidate();
        micRouted.routedSequence = new Integer[]{AudioDeviceInfo.TYPE_BUILTIN_MIC};

        final RoutingAudioService.CaptureCandidate selected = RoutingAudioService.selectVerifiedFmCapture(
                new int[]{11},
                PcmFormat.PCM16_STEREO_48000,
                source -> micRouted,
                100,
                5
        );

        assertNull(selected);
        assertTrue(micRouted.stopped);
        assertTrue(micRouted.released);
    }

    @Test
    public void waitsForDelayedFmRouteEstablishmentWithinTimeout() {
        final FakeCaptureCandidate delayed = new FakeCaptureCandidate();
        delayed.routedSequence = new Integer[]{null, null, AudioDeviceInfo.TYPE_FM_TUNER};

        final RoutingAudioService.CaptureCandidate selected = RoutingAudioService.selectVerifiedFmCapture(
                new int[]{11},
                PcmFormat.PCM16_STEREO_48000,
                source -> delayed,
                200,
                5
        );

        assertNotNull(selected);
        assertSame(delayed, selected);
        assertFalse(delayed.released);
    }

    @Test
    public void detectsFmRouteLossDuringCapture() {
        assertTrue(RoutingAudioService.isVerifiedFmRoute(
                AudioRecord.RECORDSTATE_RECORDING,
                AudioDeviceInfo.TYPE_FM_TUNER
        ));
        assertFalse(RoutingAudioService.isVerifiedFmRoute(
                AudioRecord.RECORDSTATE_RECORDING,
                AudioDeviceInfo.TYPE_BUILTIN_MIC
        ));
        assertFalse(RoutingAudioService.isVerifiedFmRoute(
                AudioRecord.RECORDSTATE_STOPPED,
                AudioDeviceInfo.TYPE_FM_TUNER
        ));
    }

    @Test
    public void captureConsumersCheckStopsCaptureOnlyWhenNoConsumersRemain() {
        // Bluetooth -> startRecord -> switch to wired -> stopRecord (pre-roll off): no consumers left.
        assertTrue(RoutingAudioService.hasCaptureConsumers(false, false, true));
        assertTrue(RoutingAudioService.hasCaptureConsumers(false, true, true));
        assertTrue(RoutingAudioService.hasCaptureConsumers(false, true, false));
        assertFalse(RoutingAudioService.hasCaptureConsumers(false, false, false));

        // Capture stays alive when either pre-roll or Bluetooth remains active after stopRecord.
        assertTrue(RoutingAudioService.hasCaptureConsumers(true, false, false));
        assertTrue(RoutingAudioService.hasCaptureConsumers(false, false, true));
    }

    @Test
    public void deferredPreRollSuppressesBackgroundToastAndRecoversOnceWhenVisible() {
        final RoutingAudioService.PreRollRetryState retry = new RoutingAudioService.PreRollRetryState();
        final List<String> toasts = new ArrayList<>();
        final AtomicInteger starts = new AtomicInteger();
        final AtomicInteger deferrals = new AtomicInteger();
        final AtomicBoolean visible = new AtomicBoolean(false);

        final RoutingAudioService.PreRollCaptureStarter starter = () -> {
            starts.incrementAndGet();

            if (!visible.get()) {
                throw RecordError.captureDeferred("Open RFM Radio to start FM capture");
            }
        };

        // Background start defers silently without alarming toast.
        retry.onAutoStart(true, true, starter, (msg, err) -> toasts.add(msg), deferrals::incrementAndGet);
        assertTrue(retry.deferred);
        assertEquals(1, starts.get());
        assertEquals(1, deferrals.get());
        assertTrue(toasts.isEmpty());

        // App becomes visible -> retries once and activates capture.
        visible.set(true);
        retry.onRetryVisible(true, true, false, true, starter, (msg, err) -> toasts.add(msg), deferrals::incrementAndGet);
        assertFalse(retry.deferred);
        assertEquals(2, starts.get());
        assertTrue(toasts.isEmpty());

        // Repeated foreground transitions do not open duplicate readers.
        retry.onRetryVisible(true, true, true, true, starter, (msg, err) -> toasts.add(msg), deferrals::incrementAndGet);
        retry.onRetryVisible(true, true, false, true, starter, (msg, err) -> toasts.add(msg), deferrals::incrementAndGet);
        assertEquals(2, starts.get());
    }

    @Test
    public void deferredPreRollRespectsHistoryOffPermissionDenialShutdownAndGenuineErrors() {
        final RoutingAudioService.PreRollRetryState retry = new RoutingAudioService.PreRollRetryState();
        final List<String> toasts = new ArrayList<>();
        final AtomicInteger starts = new AtomicInteger();

        // History off -> never starts or defers.
        retry.onAutoStart(false, true, starts::incrementAndGet, (msg, err) -> toasts.add(msg), () -> {});
        assertFalse(retry.deferred);
        assertEquals(0, starts.get());

        // Permission denied -> defers silently and does not start while permission remains missing.
        retry.onAutoStart(true, false, starts::incrementAndGet, (msg, err) -> toasts.add(msg), () -> {});
        assertTrue(retry.deferred);
        retry.onRetryVisible(true, true, false, false, starts::incrementAndGet, (msg, err) -> toasts.add(msg), () -> {});
        assertEquals(0, starts.get());
        assertTrue(toasts.isEmpty());

        // Shutdown before visibility clears deferral and prevents late start.
        retry.clear();
        retry.onRetryVisible(false, true, false, true, starts::incrementAndGet, (msg, err) -> toasts.add(msg), () -> {});
        assertEquals(0, starts.get());

        // Genuine error during retry reports once and does not spin on further foreground transitions.
        retry.onAutoStart(
                true,
                true,
                () -> { throw RecordError.captureDeferred("Open RFM Radio to start FM capture"); },
                (msg, err) -> toasts.add(msg),
                () -> {}
        );
        assertTrue(retry.deferred);
        assertTrue(toasts.isEmpty());

        retry.onRetryVisible(
                true,
                true,
                false,
                true,
                () -> {
                    starts.incrementAndGet();
                    throw new RecordError("FM Tuner input device not found");
                },
                (msg, err) -> toasts.add(msg),
                () -> {}
        );
        assertFalse(retry.deferred);
        assertEquals(1, starts.get());
        assertEquals(List.of("FM Tuner input device not found"), toasts);

        retry.onRetryVisible(true, true, false, true, starts::incrementAndGet, (msg, err) -> toasts.add(msg), () -> {});
        assertEquals(1, starts.get());
    }
}
