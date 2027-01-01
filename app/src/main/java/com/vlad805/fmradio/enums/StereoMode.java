package com.vlad805.fmradio.enums;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/** Requested reception policy, independent of the receiver's stereo indication. */
public enum StereoMode {
    AUTO("auto"),
    PREFER_STEREO("prefer_stereo"),
    MONO("mono");

    private final String mPreferenceValue;

    StereoMode(final String value) {
        mPreferenceValue = value;
    }

    @NonNull
    public String getPreferenceValue() {
        return mPreferenceValue;
    }

    @NonNull
    public static StereoMode fromPreferenceValue(@Nullable final String value) {
        for (final StereoMode mode : values()) {
            if (mode.mPreferenceValue.equals(value)) {
                return mode;
            }
        }

        return AUTO;
    }

    @NonNull
    public StereoMode effectiveFor(@Nullable final TunerDriver driver) {
        return this == PREFER_STEREO && (driver == null || !driver.supportsPreferStereo()) ? AUTO : this;
    }
}
