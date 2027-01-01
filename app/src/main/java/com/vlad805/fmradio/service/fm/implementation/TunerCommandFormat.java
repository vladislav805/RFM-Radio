package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.enums.StereoMode;
import com.vlad805.fmradio.enums.TunerDriver;

import java.util.Locale;

final class TunerCommandFormat {
    private TunerCommandFormat() {
    }

    static String regionName(final int regionId) {
        switch (regionId) {
            case 2:
                return "jp";
            case 3:
                return "jp_wide";
            case 4:
                return "us";
            case 1:
            default:
                return "eu";
        }
    }

    static int spacingKhz(final int spacingId) {
        switch (spacingId) {
            case 1:
                return 50;
            case 3:
                return 200;
            case 2:
            default:
                return 100;
        }
    }

    static String signalThresholdName(final String threshold) {
        if (threshold == null) {
            return "weak";
        }
        switch (threshold) {
            case "very_weak":
            case "weak":
            case "strong":
            case "very_strong": {
                return threshold;
            }

            default: {
                return "weak";
            }
        }
    }

    static boolean shouldApplyPreference(final TunerDriver driver, final String key) {
        if (driver == null || !driver.hasKnownCapabilities() || key == null) {
            return true;
        }
        switch (key) {
            case Storage.Key.TUNER_SOFT_MUTE:
                return driver.supportsSoftMute();
            case Storage.Key.TUNER_NOTCH_FILTER:
                return driver.supportsNotchFilter();
            case Storage.Key.TUNER_ANTENNA:
                return driver.supportsAntenna();
            case Storage.Key.RDS_AUTO_AF:
                return driver.supportsAutoAf();
            default:
                return true;
        }
    }

    static String stereoArgument(final TunerDriver driver, final StereoMode mode) {
        return mode.effectiveFor(driver).getPreferenceValue();
    }

    static String enable(
            final TunerDriver driver,
            final int frequencyKhz,
            final int regionId,
            final int spacingId,
            final StereoMode stereo,
            final boolean softMute,
            final int antenna,
            final boolean autoAf
    ) {
        final boolean known = driver != null && driver.hasKnownCapabilities();
        final boolean effectiveSoftMute = (!known || driver.supportsSoftMute()) ? softMute : true;
        final int effectiveAntenna = (!known || driver.supportsAntenna()) ? antenna : 0;
        final boolean effectiveAutoAf = (!known || driver.supportsAutoAf()) && autoAf;

        return String.format(
                Locale.US,
                "enable freq=%d region=%s spacing=%d stereo=%s soft_mute=%d antenna=%d af=%d",
                frequencyKhz,
                regionName(regionId),
                spacingKhz(spacingId),
                stereoArgument(driver, stereo),
                effectiveSoftMute ? 1 : 0,
                effectiveAntenna,
                effectiveAutoAf ? 1 : 0
        );
    }
}
