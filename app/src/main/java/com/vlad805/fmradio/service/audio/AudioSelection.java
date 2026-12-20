package com.vlad805.fmradio.service.audio;

import android.os.Build;
import androidx.annotation.Nullable;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.recording.PcmFormat;

public final class AudioSelection {
    public static final int API_ROUTED_MIN = 26;

    public enum Path {
        NONE,
        PCM_LOOPBACK,
        MEDIATEK_PATCH,
        QUALCOMM_ROUTED,
        SAMSUNG_ROUTED
    }

    private final Path mPath;

    private AudioSelection(final Path path) {
        mPath = path;
    }

    public static AudioSelection resolve(final TunerDriver driver) {
        return resolve(driver, Build.VERSION.SDK_INT);
    }

    public static AudioSelection resolve(final TunerDriver driver, final int sdkInt) {
        if (driver == null || driver == TunerDriver.NONE) {
            return new AudioSelection(Path.NONE);
        }

        final Path path;
        if (driver == TunerDriver.MEDIATEK) {
            return new AudioSelection(Path.MEDIATEK_PATCH);
        }
        if (sdkInt >= API_ROUTED_MIN) {
            path = driver == TunerDriver.V4L2_EXYNOS ? Path.SAMSUNG_ROUTED : Path.QUALCOMM_ROUTED;
        } else {
            path = Path.PCM_LOOPBACK;
        }
        return new AudioSelection(path);
    }

    public Path path() {
        return mPath;
    }

    @Nullable
    public PcmFormat pcmFormat() {
        if (mPath == Path.MEDIATEK_PATCH) {
            return null;
        }
        return (mPath == Path.QUALCOMM_ROUTED || mPath == Path.SAMSUNG_ROUTED)
                ? PcmFormat.PCM16_STEREO_48000
                : PcmFormat.PCM16_STEREO_44100;
    }
}
