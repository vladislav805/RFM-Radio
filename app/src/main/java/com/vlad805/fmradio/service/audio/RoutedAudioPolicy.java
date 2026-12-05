package com.vlad805.fmradio.service.audio;

import android.media.MediaRecorder;

public interface RoutedAudioPolicy {
    interface CapturePcmProcessor {
        void process(short[] buffer, int length);
    }

    void applyRoute(boolean enabled, AudioOutput output, boolean updateVolume);

    void onMusicVolumeChanged(AudioOutput output);

    AudioOutput getOutput(AudioOutput requestedOutput);

    void afterOutputChanged(AudioOutput output);

    default int[] getCaptureAudioSources() {
        return new int[]{MediaRecorder.AudioSource.DEFAULT};
    }

    default void beforeCaptureStart() {
    }

    default void onCaptureStartFailed() {
    }

    default void onCaptureStarted(RoutingAudioService.RemoteVolumeHost remoteVolumeHost) {
    }

    default void onCaptureStopped(RoutingAudioService.RemoteVolumeHost remoteVolumeHost) {
    }

    default CapturePcmProcessor createCapturePcmProcessor(int recordBufferShorts) {
        return null;
    }
}
