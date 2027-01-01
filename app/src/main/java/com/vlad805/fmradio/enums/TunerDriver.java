package com.vlad805.fmradio.enums;

public enum TunerDriver {
    V4L2_QCOM(true, true, true, true, true, true, false, 95000),
    V4L2_RTC6226(true, false, false, false, true, true, false, 95000),
    V4L2_EXYNOS(false, false, false, false, false, false, true, 90000),
    HCI_QCOM(true, true, true, true, true, true, true, 95000),
    NONE(false, false, false, false, false, false, false, 95000);

    private final boolean mSupportsSoftMute;
    private final boolean mSupportsNotchFilter;
    private final boolean mSupportsAntenna;
    private final boolean mSupportsAutoAf;
    private final boolean mSupportsJapanWide;
    private final boolean mSupportsStereoDetection;
    private final boolean mSupportsClockTime;
    private final int mJapanStandardUpperKhz;

    TunerDriver(
            final boolean supportsSoftMute,
            final boolean supportsNotchFilter,
            final boolean supportsAntenna,
            final boolean supportsAutoAf,
            final boolean supportsJapanWide,
            final boolean supportsStereoDetection,
            final boolean supportsClockTime,
            final int japanStandardUpperKhz
    ) {
        mSupportsSoftMute = supportsSoftMute;
        mSupportsNotchFilter = supportsNotchFilter;
        mSupportsAntenna = supportsAntenna;
        mSupportsAutoAf = supportsAutoAf;
        mSupportsJapanWide = supportsJapanWide;
        mSupportsStereoDetection = supportsStereoDetection;
        mSupportsClockTime = supportsClockTime;
        mJapanStandardUpperKhz = japanStandardUpperKhz;
    }

    /**
     * Returns true when this enum represents a concrete detected backend whose
     * capability flags are known. Callers should guard UI feature disabling and
     * band narrowing with this check so an unresolved cold-start {@link #NONE}
     * state does not prematurely hide or disable Qualcomm features.
     */
    public boolean hasKnownCapabilities() {
        return this != NONE;
    }

    public boolean supportsSoftMute() {
        return mSupportsSoftMute;
    }

    public boolean supportsNotchFilter() {
        return mSupportsNotchFilter;
    }

    public boolean supportsAntenna() {
        return mSupportsAntenna;
    }

    public boolean supportsAutoAf() {
        return mSupportsAutoAf;
    }

    public boolean supportsJapanWide() {
        return mSupportsJapanWide;
    }

    public boolean supportsPreferStereo() {
        return this == HCI_QCOM;
    }

    public boolean needsStereoAfterSpacing() {
        return this != HCI_QCOM;
    }

    public boolean supportsStereoDetection() {
        return mSupportsStereoDetection;
    }

    public boolean supportsClockTime() {
        return mSupportsClockTime;
    }

    public int getJapanStandardUpperKhz() {
        return mJapanStandardUpperKhz;
    }
}
