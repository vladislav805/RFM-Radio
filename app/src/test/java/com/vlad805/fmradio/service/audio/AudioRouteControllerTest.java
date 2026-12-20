package com.vlad805.fmradio.service.audio;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.service.recording.IAudioRecordable;
import com.vlad805.fmradio.service.recording.IFMRecorder;
import com.vlad805.fmradio.service.recording.PcmFormat;

import org.junit.Test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

public class AudioRouteControllerTest {
    private static final AudioRouteController.ConnectedDevices NO_DEVICES =
            new AudioRouteController.ConnectedDevices(false, false);
    private static final AudioRouteController.ConnectedDevices WIRED_ONLY =
            new AudioRouteController.ConnectedDevices(true, false);
    private static final AudioRouteController.ConnectedDevices BT_ONLY =
            new AudioRouteController.ConnectedDevices(false, true);
    private static final AudioRouteController.ConnectedDevices WIRED_AND_BT =
            new AudioRouteController.ConnectedDevices(true, true);

    @Test
    public void initialRouteMatchesConnectedDevices() {
        final AudioRouteController withoutHeadphones = new AudioRouteController(
                NO_DEVICES,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        assertEquals(AudioOutput.SPEAKER, withoutHeadphones.getCurrentOutput());

        final AudioRouteController withHeadphones = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        assertEquals(AudioOutput.HEADPHONES, withHeadphones.getCurrentOutput());

        final AudioRouteController withBluetoothOnly = new AudioRouteController(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        assertEquals(AudioOutput.SPEAKER, withBluetoothOnly.getCurrentOutput());
    }

    @Test
    public void playbackStartRefreshesRouteForOfflinePlugAndUnplug() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        assertEquals(AudioOutput.HEADPHONES, controller.getCurrentOutput());

        final AudioRouteController.Decision startedWithoutWire = controller.onPlaybackStart(NO_DEVICES);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, startedWithoutWire.action);
        assertEquals(AudioOutput.SPEAKER, startedWithoutWire.targetOutput);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());

        final AudioRouteController.Decision startedWithWire = controller.onPlaybackStart(WIRED_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, startedWithWire.action);
        assertEquals(AudioOutput.HEADPHONES, startedWithWire.targetOutput);
        assertEquals(AudioOutput.HEADPHONES, controller.getCurrentOutput());
    }

    @Test
    public void stopAndRestartAfterBluetoothResetsToHardwareDefault() {
        final AudioRouteController controller = new AudioRouteController(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(BT_ONLY);

        final AudioRouteController.Decision btSelect = controller.onUserSelect(AudioOutput.BLUETOOTH, BT_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, btSelect.action);
        assertEquals(AudioOutput.BLUETOOTH, btSelect.targetOutput);

        controller.onPlaybackStop();
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());

        final AudioRouteController.Decision restart = controller.onPlaybackStart(WIRED_AND_BT);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, restart.action);
        assertEquals(AudioOutput.HEADPHONES, restart.targetOutput);
    }

    @Test
    public void duplicateSnapshotFromInitialDeviceCallbackIsIgnored() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(WIRED_ONLY);
        controller.onUserSelect(AudioOutput.SPEAKER, WIRED_ONLY);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());

        final AudioRouteController.Decision duplicate = controller.onDevicesChanged(WIRED_ONLY);
        assertEquals(AudioRouteController.Decision.Action.NONE, duplicate.action);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());
    }

    @Test
    public void pluggingWiredHeadphonesSwitchesFromSpeakerToHeadphones() {
        final AudioRouteController controller = new AudioRouteController(
                NO_DEVICES,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(NO_DEVICES);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());

        final AudioRouteController.Decision decision = controller.onDevicesChanged(WIRED_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, decision.action);
        assertEquals(AudioOutput.HEADPHONES, decision.targetOutput);
        assertEquals(AudioOutput.SPEAKER, decision.previousOutput);
        assertEquals(AudioOutput.HEADPHONES, controller.getCurrentOutput());
    }

    @Test
    public void pluggingWiredHeadphonesAsAntennaKeepsBluetoothActive() {
        final AudioRouteController controller = new AudioRouteController(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(BT_ONLY);
        controller.onUserSelect(AudioOutput.BLUETOOTH, BT_ONLY);

        final AudioRouteController.Decision decision = controller.onDevicesChanged(WIRED_AND_BT);
        assertEquals(AudioRouteController.Decision.Action.NONE, decision.action);
        assertEquals(AudioOutput.BLUETOOTH, controller.getCurrentOutput());
    }

    @Test
    public void unpluggingWiredHeadphonesStopsPlaybackWhenConfigured() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(WIRED_ONLY);

        final AudioRouteController.Decision decision = controller.onDevicesChanged(NO_DEVICES);
        assertEquals(AudioRouteController.Decision.Action.STOP_PLAYBACK, decision.action);
        assertNull(decision.targetOutput);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());
    }

    @Test
    public void unpluggingWiredHeadphonesSwitchesToSpeakerWhenConfigured() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER
        );
        controller.onPlaybackStart(WIRED_ONLY);

        final AudioRouteController.Decision decision = controller.onDevicesChanged(NO_DEVICES);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, decision.action);
        assertEquals(AudioOutput.SPEAKER, decision.targetOutput);
        assertEquals(AudioOutput.HEADPHONES, decision.previousOutput);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());
    }

    @Test
    public void unpluggingWiredHeadphonesWhileOnSpeakerOrBluetoothDoesNothing() {
        final AudioRouteController speakerController = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        speakerController.onPlaybackStart(WIRED_ONLY);
        speakerController.onUserSelect(AudioOutput.SPEAKER, WIRED_ONLY);

        assertEquals(
                AudioRouteController.Decision.Action.NONE,
                speakerController.onDevicesChanged(NO_DEVICES).action
        );
        assertEquals(AudioOutput.SPEAKER, speakerController.getCurrentOutput());

        final AudioRouteController btController = new AudioRouteController(
                WIRED_AND_BT,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        btController.onPlaybackStart(WIRED_AND_BT);
        btController.onUserSelect(AudioOutput.BLUETOOTH, WIRED_AND_BT);

        assertEquals(
                AudioRouteController.Decision.Action.NONE,
                btController.onDevicesChanged(BT_ONLY).action
        );
        assertEquals(AudioOutput.BLUETOOTH, btController.getCurrentOutput());
    }

    @Test
    public void disconnectingBluetoothFallsBackToWiredHeadphonesOrFollowsDisconnectBehavior() {
        final AudioRouteController stopWithWire = new AudioRouteController(
                WIRED_AND_BT,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        stopWithWire.onPlaybackStart(WIRED_AND_BT);
        stopWithWire.onUserSelect(AudioOutput.BLUETOOTH, WIRED_AND_BT);

        final AudioRouteController.Decision wireFallback = stopWithWire.onDevicesChanged(WIRED_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, wireFallback.action);
        assertEquals(AudioOutput.HEADPHONES, wireFallback.targetOutput);
        assertEquals(AudioOutput.BLUETOOTH, wireFallback.previousOutput);

        final AudioRouteController stopWithoutWire = new AudioRouteController(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        stopWithoutWire.onPlaybackStart(BT_ONLY);
        stopWithoutWire.onUserSelect(AudioOutput.BLUETOOTH, BT_ONLY);

        assertEquals(
                AudioRouteController.Decision.Action.STOP_PLAYBACK,
                stopWithoutWire.onDevicesChanged(NO_DEVICES).action
        );

        final AudioRouteController fallbackToWire = new AudioRouteController(
                WIRED_AND_BT,
                AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER
        );
        fallbackToWire.onPlaybackStart(WIRED_AND_BT);
        fallbackToWire.onUserSelect(AudioOutput.BLUETOOTH, WIRED_AND_BT);

        final AudioRouteController.Decision wireDecision = fallbackToWire.onDevicesChanged(WIRED_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, wireDecision.action);
        assertEquals(AudioOutput.HEADPHONES, wireDecision.targetOutput);
        assertEquals(AudioOutput.BLUETOOTH, wireDecision.previousOutput);

        final AudioRouteController fallbackToSpeaker = new AudioRouteController(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER
        );
        fallbackToSpeaker.onPlaybackStart(BT_ONLY);
        fallbackToSpeaker.onUserSelect(AudioOutput.BLUETOOTH, BT_ONLY);

        final AudioRouteController.Decision speakerDecision = fallbackToSpeaker.onDevicesChanged(NO_DEVICES);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, speakerDecision.action);
        assertEquals(AudioOutput.SPEAKER, speakerDecision.targetOutput);
        assertEquals(AudioOutput.BLUETOOTH, speakerDecision.previousOutput);
    }

    @Test
    public void connectingBluetoothDoesNotHijackCurrentOutput() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(WIRED_ONLY);

        final AudioRouteController.Decision decision = controller.onDevicesChanged(WIRED_AND_BT);
        assertEquals(AudioRouteController.Decision.Action.NONE, decision.action);
        assertEquals(AudioOutput.HEADPHONES, controller.getCurrentOutput());
    }

    @Test
    public void manualSelectionRejectsUnavailableOutputsAndRevertsOnFailure() {
        final AudioRouteController controller = new AudioRouteController(
                NO_DEVICES,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(NO_DEVICES);

        assertEquals(
                AudioRouteController.Decision.Action.NONE,
                controller.onUserSelect(AudioOutput.HEADPHONES, NO_DEVICES).action
        );
        assertEquals(
                AudioRouteController.Decision.Action.NONE,
                controller.onUserSelect(AudioOutput.BLUETOOTH, NO_DEVICES).action
        );

        final AudioRouteController.Decision btSelect = controller.onUserSelect(AudioOutput.BLUETOOTH, BT_ONLY);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, btSelect.action);
        assertEquals(AudioOutput.BLUETOOTH, controller.getCurrentOutput());

        final AudioOutput reverted = controller.onApplyFailed(AudioOutput.SPEAKER, BT_ONLY);
        assertEquals(AudioOutput.SPEAKER, reverted);
        assertEquals(AudioOutput.SPEAKER, controller.getCurrentOutput());
    }

    @Test
    public void liveDisconnectBehaviorUpdateAppliesImmediately() {
        final AudioRouteController controller = new AudioRouteController(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        controller.onPlaybackStart(WIRED_ONLY);
        controller.setDisconnectBehavior(AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER);

        final AudioRouteController.Decision decision = controller.onDevicesChanged(NO_DEVICES);
        assertEquals(AudioRouteController.Decision.Action.APPLY_OUTPUT, decision.action);
        assertEquals(AudioOutput.SPEAKER, decision.targetOutput);
    }

    @Test
    public void audioServiceRollsBackAndNotifiesWhenApplyOutputFails() {
        final FakeAudioService service = new FakeAudioService(
                WIRED_AND_BT,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        final List<AudioOutput> notified = new ArrayList<>();
        service.setOnOutputChangedListener(notified::add);
        service.startAudio();
        service.failNextApply = true;

        service.setOutput(AudioOutput.BLUETOOTH);

        assertEquals(AudioOutput.HEADPHONES, service.getOutput());
        assertEquals(
                Arrays.asList("HEADPHONES->BLUETOOTH(fail)", "BLUETOOTH->HEADPHONES(ok)"),
                service.appliedTransitions
        );
        assertEquals(Arrays.asList(AudioOutput.HEADPHONES, AudioOutput.HEADPHONES), notified);
    }

    @Test
    public void audioServiceRecoversWhenBluetoothCaptureIsLost() {
        final FakeAudioService service = new FakeAudioService(
                BT_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        final List<AudioOutput> notified = new ArrayList<>();
        service.setOnOutputChangedListener(notified::add);
        service.startAudio();
        service.setOutput(AudioOutput.BLUETOOTH);
        assertEquals(AudioOutput.BLUETOOTH, service.getOutput());

        service.handleBluetoothCaptureLost();

        assertEquals(AudioOutput.SPEAKER, service.getOutput());
        assertEquals(
                Arrays.asList("SPEAKER->BLUETOOTH(ok)", "BLUETOOTH->SPEAKER(ok)"),
                service.appliedTransitions
        );
        assertEquals(
                Arrays.asList(AudioOutput.SPEAKER, AudioOutput.BLUETOOTH, AudioOutput.SPEAKER),
                notified
        );
    }

    @Test
    public void audioServiceTriggersStopOrSpeakerSwitchOnLiveDeviceUpdate() {
        final FakeAudioService service = new FakeAudioService(
                WIRED_ONLY,
                AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
        );
        final AtomicInteger stopCount = new AtomicInteger(0);
        service.setOnDisconnectStopListener(stopCount::incrementAndGet);
        service.startAudio();

        service.devices.set(NO_DEVICES);
        service.onAudioDevicesUpdated();
        assertEquals(1, stopCount.get());

        // Switching policy live to SWITCH_TO_SPEAKER routes to speaker instead of stopping.
        service.devices.set(WIRED_ONLY);
        service.startAudio();
        service.setDisconnectBehavior(AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER);
        service.devices.set(NO_DEVICES);
        service.onAudioDevicesUpdated();

        assertEquals(1, stopCount.get());
        assertEquals(AudioOutput.SPEAKER, service.getOutput());
        assertEquals(Arrays.asList("HEADPHONES->SPEAKER(ok)"), service.appliedTransitions);
    }

    private static final class FakeAudioService extends AudioService implements IAudioRecordable {
        final AtomicReference<AudioRouteController.ConnectedDevices> devices;
        boolean active = false;
        boolean failNextApply = false;
        final List<String> appliedTransitions = new ArrayList<>();

        FakeAudioService(
                final AudioRouteController.ConnectedDevices initialDevices,
                final AudioRouteController.DisconnectBehavior behavior
        ) {
            this(new AtomicReference<>(initialDevices), behavior);
        }

        private FakeAudioService(
                final AtomicReference<AudioRouteController.ConnectedDevices> devicesRef,
                final AudioRouteController.DisconnectBehavior behavior
        ) {
            super(null, 0, behavior, devicesRef::get);
            this.devices = devicesRef;
        }

        @Override
        protected boolean isAudioActive() {
            return active;
        }

        @Override
        protected boolean applyAudioOutput(
                @NonNull final AudioOutput target,
                @Nullable final AudioOutput previous
        ) {
            if (failNextApply) {
                failNextApply = false;
                appliedTransitions.add(previous + "->" + target + "(fail)");
                return false;
            }

            appliedTransitions.add(previous + "->" + target + "(ok)");
            return true;
        }

        @Override
        public void startAudio() {
            final AudioOutput initial = resolvePlaybackStartOutput();
            active = true;
            notifyOutputChanged(initial);
        }

        @Override
        public void stopAudio() {
            active = false;
            mRouteController.onPlaybackStop();
        }

        @Override
        public PcmFormat getPcmFormat() {
            return PcmFormat.PCM16_STEREO_48000;
        }

        @Override
        public void startRecord(final IFMRecorder recorder) {
        }

        @Override
        public void stopRecord() {
        }
    }
}
