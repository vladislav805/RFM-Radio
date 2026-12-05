package com.vlad805.fmradio.service.audio;

import android.media.AudioManager;
import android.media.MediaRecorder;
import android.util.Log;

import androidx.media.VolumeProviderCompat;

import com.vlad805.fmradio.helper.Audio;

public final class SamsungS610Audio implements RoutedAudioPolicy {
    private static final String TAG = "SamsungS610Audio";
    private static final String PARAM_FMRADIO_MUTE = "g_fmradio_mute";
    private static final String PARAM_FMRADIO_ENABLE = "g_fmradio_enable";
    // Intentionally spelled "fmradio_recoding" (without 'r') to match Samsung's audio HAL key.
    private static final String PARAM_FMRADIO_RECORDING = "fmradio_recoding";

    private static final int SAMSUNG_FM_AUDIO_SOURCE = 11;
    private static final int[] S610_VOLUME_GAINS = {
            0, 16, 23, 32, 45, 64, 90, 128, 181, 256, 362, 512, 724, 1024, 1447, 2047
    };
    private static final float S610_MAX_COMPENSATION_GAIN = 64.0f;

    public interface HardwareVolumeController {
        interface Completion {
            void onApplied(int volume0To15);
            void onFailed();
        }

        void setVolume(int volume0To15, Completion completion);
    }

    public interface ForceUseFallback {
        void setForceUse(int usage, int config);
    }

    private final AudioManager mAudioManager;
    private final HardwareVolumeController mHardwareVolumeController;
    private final ForceUseFallback mForceUseFallback;
    private final Object mVolumeLock = new Object();
    private final Object mRecordingVolumeLock = new Object();
    private int mRequestedVolume = -1;
    private volatile int mAppliedVolume = -1;
    private int mPendingGeneration = 0;
    private volatile VolumeProviderCompat mRecordingVolumeProvider;

    public SamsungS610Audio(
            final AudioManager audioManager,
            final HardwareVolumeController hardwareVolumeController
    ) {
        this(audioManager, hardwareVolumeController, null);
    }

    public SamsungS610Audio(
            final AudioManager audioManager,
            final HardwareVolumeController hardwareVolumeController,
            final ForceUseFallback forceUseFallback
    ) {
        mAudioManager = audioManager;
        mHardwareVolumeController = hardwareVolumeController;
        mForceUseFallback = forceUseFallback;
    }

    public int getAppliedVolume() {
        return mAppliedVolume;
    }

    @Override
    public int[] getCaptureAudioSources() {
        return new int[]{SAMSUNG_FM_AUDIO_SOURCE, MediaRecorder.AudioSource.DEFAULT};
    }

    @Override
    public void beforeCaptureStart() {
        if (mAudioManager != null) {
            sendAudioParameter(PARAM_FMRADIO_RECORDING, "on");
        }
    }

    @Override
    public void onCaptureStartFailed() {
        if (mAudioManager != null) {
            sendAudioParameter(PARAM_FMRADIO_RECORDING, "off");
        }
    }

    @Override
    public void onCaptureStarted(final RoutingAudioService.RemoteVolumeHost remoteVolumeHost) {
        synchronized (mRecordingVolumeLock) {
            if (mAudioManager == null || mRecordingVolumeProvider != null) {
                return;
            }

            final int maxVolume = Math.max(1, mAudioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
            final int currentVolume = Math.max(
                    0,
                    Math.min(maxVolume, mAudioManager.getStreamVolume(AudioManager.STREAM_MUSIC))
            );

            final VolumeProviderCompat provider = new VolumeProviderCompat(
                    VolumeProviderCompat.VOLUME_CONTROL_ABSOLUTE,
                    maxVolume,
                    currentVolume
            ) {
                @Override
                public void onAdjustVolume(final int direction) {
                    if (direction != 0) {
                        adjustStreamVolume(direction);
                    }
                }

                @Override
                public void onSetVolumeTo(final int volume) {
                    setStreamVolume(volume);
                }
            };

            mRecordingVolumeProvider = provider;
            if (remoteVolumeHost != null) {
                remoteVolumeHost.setRemoteVolumeProvider(provider);
            }
        }
    }

    @Override
    public void onCaptureStopped(final RoutingAudioService.RemoteVolumeHost remoteVolumeHost) {
        synchronized (mRecordingVolumeLock) {
            final boolean hadProvider = mRecordingVolumeProvider != null;
            mRecordingVolumeProvider = null;

            if (hadProvider && remoteVolumeHost != null) {
                remoteVolumeHost.setRemoteVolumeProvider(null);
            }
        }

        if (mAudioManager != null) {
            sendAudioParameter(PARAM_FMRADIO_RECORDING, "off");
        }
    }

    @Override
    public CapturePcmProcessor createCapturePcmProcessor(final int recordBufferShorts) {
        final GainCompensationTracker gainTracker = new GainCompensationTracker(
                recordBufferShorts,
                getAppliedVolume()
        );
        return (buffer, length) -> {
            final int gainIndex = gainTracker.nextEffectiveVolume(getAppliedVolume(), length);
            compensateVolume(buffer, length, gainIndex);
        };
    }

    @Override
    public void applyRoute(final boolean enabled, final AudioOutput output, final boolean updateVolume) {
        if (mAudioManager == null) {
            return;
        }
        if (!enabled) {
            resetVolumeState();
        }
        sendAudioParameter(PARAM_FMRADIO_MUTE, "true");
        applyFrameworkRoute(enabled && output == AudioOutput.SPEAKER);
        if (enabled) {
            if (updateVolume) {
                applyVolume();
            }
            sendAudioParameter(PARAM_FMRADIO_MUTE, "false");
            sendAudioParameter(PARAM_FMRADIO_ENABLE, "true");
            return;
        }
        sendAudioParameter(PARAM_FMRADIO_ENABLE, "false");
    }

    @Override
    public void onMusicVolumeChanged(final AudioOutput output) {
        if (mAudioManager == null) {
            return;
        }
        applyVolume();
    }

    @Override
    public AudioOutput getOutput(final AudioOutput requestedOutput) {
        return requestedOutput;
    }

    @Override
    public void afterOutputChanged(final AudioOutput output) {
    }

    private void applyVolume() {
        try {
            final int volumeIndex = mAudioManager.getStreamVolume(AudioManager.STREAM_MUSIC);
            final VolumeProviderCompat volumeProvider = mRecordingVolumeProvider;
            if (volumeProvider != null) {
                volumeProvider.setCurrentVolume(volumeIndex);
            }
            final int maxVolume = mAudioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
            final int scaled = maxVolume > 0
                    ? Math.max(0, Math.min(15, Math.round(volumeIndex * 15f / maxVolume)))
                    : 0;
            Log.d(TAG, "applyVolume(exynos): index=" + volumeIndex + "/" + maxVolume + " scaled=" + scaled);
            applyVolumeIndex(scaled);
        } catch (Throwable t) {
            Log.e(TAG, "applyVolume failed", t);
        }
    }

    void resetVolumeState() {
        synchronized (mVolumeLock) {
            mRequestedVolume = -1;
            mAppliedVolume = -1;
            mPendingGeneration++;
        }
    }

    void applyVolumeIndex(final int scaled) {
        final int clamped = Math.max(0, Math.min(15, scaled));
        final int generation;
        synchronized (mVolumeLock) {
            if (clamped == mRequestedVolume) {
                return;
            }
            mRequestedVolume = clamped;
            generation = ++mPendingGeneration;
        }
        if (mHardwareVolumeController == null) {
            synchronized (mVolumeLock) {
                if (generation == mPendingGeneration) {
                    mRequestedVolume = mAppliedVolume;
                }
            }
            return;
        }
        mHardwareVolumeController.setVolume(clamped, new HardwareVolumeController.Completion() {
            @Override
            public void onApplied(final int volume0To15) {
                synchronized (mVolumeLock) {
                    // Note: during a full-band scan native responds "ok" immediately and applies
                    // desired_volume_ on scan completion while hardware mute is active.
                    if (generation == mPendingGeneration) {
                        mAppliedVolume = Math.max(0, Math.min(15, volume0To15));
                    }
                }
            }

            @Override
            public void onFailed() {
                synchronized (mVolumeLock) {
                    if (generation == mPendingGeneration) {
                        mRequestedVolume = mAppliedVolume;
                    }
                }
            }
        });
    }

    /**
     * Samsung's FM audio HAL routes analog FM playback through AudioPolicyManager
     * under usage FOR_FM (8), not FOR_COMMUNICATION (setSpeakerphoneOn) or FOR_MEDIA (1).
     * Direct AudioSystem.setForceUse() requires MODIFY_AUDIO_ROUTING on Android 11+,
     * so when it returns an error we fall back to the root fmbin process.
     */
    private void applyFrameworkRoute(final boolean speakerEnabled) {
        try {
            final int usage = Audio.resolveSamsungFmForceUsage();
            final int config = speakerEnabled ? Audio.FORCE_SPEAKER : Audio.FORCE_NONE;
            if (Audio.invokeSetForceUseDirect(usage, config) != 0 && mForceUseFallback != null) {
                mForceUseFallback.setForceUse(usage, config);
            }
        } catch (Throwable t) {
            Log.w(TAG, "applyFrameworkRoute failed for speaker=" + speakerEnabled, t);
        }
    }

    private void sendAudioParameter(final String key, final String value) {
        final String pair = key + "=" + value;
        try {
            Log.d(TAG, "setParameters: " + pair);
            mAudioManager.setParameters(pair);
        } catch (Throwable t) {
            Log.e(TAG, "setParameters failed: " + pair, t);
        }
    }

    static int computeAdjustedStreamVolume(
            final int currentVolume,
            final int maxVolume,
            final int direction
    ) {
        final int step;

        if (direction == AudioManager.ADJUST_RAISE) {
            step = 1;
        } else if (direction == AudioManager.ADJUST_LOWER) {
            step = -1;
        } else if (direction == AudioManager.ADJUST_MUTE) {
            return 0;
        } else {
            return Math.max(0, Math.min(maxVolume, currentVolume));
        }

        return Math.max(0, Math.min(maxVolume, currentVolume + step));
    }

    private void adjustStreamVolume(final int direction) {
        if (mAudioManager == null) {
            return;
        }
        final int maxVolume = mAudioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
        final int currentVolume = mAudioManager.getStreamVolume(AudioManager.STREAM_MUSIC);
        final int target = computeAdjustedStreamVolume(currentVolume, maxVolume, direction);

        if (target != currentVolume) {
            setStreamVolume(target);
        }
    }

    private void setStreamVolume(final int volume) {
        if (mAudioManager == null) {
            return;
        }

        final int maxVolume = mAudioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
        final int target = Math.max(0, Math.min(maxVolume, volume));

        Log.d(TAG, "setStreamVolume: setting STREAM_MUSIC=" + target + "/" + maxVolume);

        mAudioManager.setStreamVolume(AudioManager.STREAM_MUSIC, target, AudioManager.FLAG_SHOW_UI);

        final VolumeProviderCompat provider = mRecordingVolumeProvider;
        if (provider != null) {
            provider.setCurrentVolume(target);
        }
    }

    /**
     * Tracks Exynos hardware volume transitions across buffered PCM reads.
     * When hardware gain drops (compensation increases), samples already sitting
     * in the AudioRecord ringbuffer were captured at the older higher gain and
     * must not receive the higher compensation multiplier until drained.
     */
    static final class GainCompensationTracker {
        private final int mRecordBufferShorts;
        private int mCurrentVolume;
        private int mConservativeVolume;
        private int mDrainRemainingShorts;

        GainCompensationTracker(final int recordBufferShorts, final int initialVolume) {
            mRecordBufferShorts = Math.max(0, recordBufferShorts);
            mCurrentVolume = initialVolume;
            mConservativeVolume = initialVolume;
            mDrainRemainingShorts = 0;
        }

        int nextEffectiveVolume(final int appliedVolume, final int readShorts) {
            if (appliedVolume != mCurrentVolume) {
                if (
                        mCurrentVolume > 0 &&
                        appliedVolume > 0 &&
                        appliedVolume < mCurrentVolume
                ) {
                    mConservativeVolume = Math.max(mConservativeVolume, mCurrentVolume);
                    mDrainRemainingShorts = mRecordBufferShorts;
                } else {
                    mConservativeVolume = appliedVolume;
                    mDrainRemainingShorts = 0;
                }
                mCurrentVolume = appliedVolume;
            }

            if (mDrainRemainingShorts > 0) {
                final int effective = Math.max(mConservativeVolume, mCurrentVolume);
                mDrainRemainingShorts = Math.max(0, mDrainRemainingShorts - Math.max(0, readShorts));
                return effective;
            }
            return mCurrentVolume;
        }
    }

    static void compensateVolume(final short[] buffer, final int length, final int volumeIndex) {
        if (buffer == null || volumeIndex <= 0 || volumeIndex >= S610_VOLUME_GAINS.length - 1) {
            return;
        }

        final int chipGain = S610_VOLUME_GAINS[volumeIndex];
        if (chipGain <= 0) {
            return;
        }

        final int fullScaleGain = S610_VOLUME_GAINS[S610_VOLUME_GAINS.length - 1];
        final int maxScaledNumerator = Math.round(S610_MAX_COMPENSATION_GAIN * chipGain);
        final int numerator = Math.min(fullScaleGain, maxScaledNumerator);
        final int halfDenominator = chipGain / 2;
        final int limit = Math.min(length, buffer.length);

        for (int i = 0; i < limit; ++i) {
            final int sample = buffer[i];
            final int scaled = sample >= 0
                    ? (sample * numerator + halfDenominator) / chipGain
                    : (sample * numerator - halfDenominator) / chipGain;

            if (scaled > Short.MAX_VALUE) {
                buffer[i] = Short.MAX_VALUE;
            } else if (scaled < Short.MIN_VALUE) {
                buffer[i] = Short.MIN_VALUE;
            } else {
                buffer[i] = (short) scaled;
            }
        }
    }
}
