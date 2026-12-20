package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.enums.TunerDriver;

import org.junit.Test;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

public class TunerCommandFormatTest {
    @Test
    public void formatsAtomicEnable() {
        assertEquals(
                "enable freq=76100 region=jp_wide spacing=50 stereo=1 soft_mute=0 antenna=2 af=1",
                TunerCommandFormat.enable(76100, 3, 1, true, false, 2, true)
        );
        assertEquals(
                "enable freq=87500 region=eu spacing=100 stereo=0 soft_mute=1 antenna=0 af=0",
                TunerCommandFormat.enable(87500, 1, 2, false, true, 0, false)
        );
    }

    @Test
    public void sanitizesUnsupportedStartupPreferencesByDriver() {
        assertEquals(
                "enable freq=98500 region=eu spacing=100 stereo=1 soft_mute=0 antenna=0 af=0",
                TunerCommandFormat.enable(TunerDriver.V4L2_RTC6226, 98500, 1, 2, true, false, 1, true)
        );
        assertEquals(
                "enable freq=98500 region=eu spacing=100 stereo=1 soft_mute=1 antenna=0 af=0",
                TunerCommandFormat.enable(TunerDriver.V4L2_EXYNOS, 98500, 1, 2, true, false, 1, true)
        );
        assertEquals(
                "enable freq=98500 region=eu spacing=100 stereo=1 soft_mute=0 antenna=1 af=1",
                TunerCommandFormat.enable(TunerDriver.V4L2_QCOM, 98500, 1, 2, true, false, 1, true)
        );
        assertEquals(
                "enable freq=98500 region=eu spacing=100 stereo=1 soft_mute=0 antenna=1 af=1",
                TunerCommandFormat.enable(TunerDriver.NONE, 98500, 1, 2, true, false, 1, true)
        );
    }

    @Test
    public void gatesPreferenceCommandsByDriverCapabilities() {
        assertTrue(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_RTC6226, Storage.Key.TUNER_SOFT_MUTE));
        assertTrue(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_RTC6226, Storage.Key.TUNER_POWER_MODE));
        assertFalse(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_RTC6226, Storage.Key.TUNER_NOTCH_FILTER));
        assertFalse(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_RTC6226, Storage.Key.TUNER_ANTENNA));
        assertFalse(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_RTC6226, Storage.Key.RDS_AUTO_AF));

        assertTrue(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_QCOM, Storage.Key.TUNER_ANTENNA));
        assertTrue(TunerCommandFormat.shouldApplyPreference(TunerDriver.V4L2_QCOM, Storage.Key.RDS_AUTO_AF));
        assertTrue(TunerCommandFormat.shouldApplyPreference(TunerDriver.NONE, Storage.Key.TUNER_ANTENNA));
    }

    @Test
    public void mapsStoredRegionIds() {
        assertEquals("eu", TunerCommandFormat.regionName(1));
        assertEquals("jp", TunerCommandFormat.regionName(2));
        assertEquals("jp_wide", TunerCommandFormat.regionName(3));
        assertEquals("us", TunerCommandFormat.regionName(4));
        assertEquals("eu", TunerCommandFormat.regionName(0));
        assertEquals("eu", TunerCommandFormat.regionName(99));
    }

    @Test
    public void mapsStoredSpacingIds() {
        assertEquals(50, TunerCommandFormat.spacingKhz(1));
        assertEquals(100, TunerCommandFormat.spacingKhz(2));
        assertEquals(200, TunerCommandFormat.spacingKhz(3));
        assertEquals(100, TunerCommandFormat.spacingKhz(0));
        assertEquals(100, TunerCommandFormat.spacingKhz(99));
    }

    @Test
    public void normalizesSignalThresholdNames() {
        assertEquals("very_weak", TunerCommandFormat.signalThresholdName("very_weak"));
        assertEquals("weak", TunerCommandFormat.signalThresholdName("weak"));
        assertEquals("strong", TunerCommandFormat.signalThresholdName("strong"));
        assertEquals("very_strong", TunerCommandFormat.signalThresholdName("very_strong"));
        assertEquals("weak", TunerCommandFormat.signalThresholdName(null));
        assertEquals("weak", TunerCommandFormat.signalThresholdName("1"));
        assertEquals("weak", TunerCommandFormat.signalThresholdName("unknown"));
    }

    @Test
    public void mediaTekDoesNotRequestUnverifiedHardwareControls() {
        final TunerDriver driver = TunerDriver.MEDIATEK;
        for (String key : new String[]{Storage.Key.TUNER_SIGNAL_THRESHOLD, Storage.Key.TUNER_POWER_MODE,
                Storage.Key.TUNER_ANTENNA, Storage.Key.TUNER_NOTCH_FILTER, Storage.Key.TUNER_SOFT_MUTE,
                Storage.Key.RDS_AUTO_AF}) {
            assertFalse(key, TunerCommandFormat.shouldApplyPreference(driver, key));
        }
        assertTrue(TunerCommandFormat.shouldApplyPreference(driver, Storage.Key.TUNER_STEREO));
        assertFalse(driver.supportsPcmCapture());
        assertFalse(driver.supportsStereoDetection());
        assertTrue(driver.supportsJapanWide());
        assertEquals(90000, driver.getJapanStandardUpperKhz());
        assertEquals("enable freq=98500 region=eu spacing=100 stereo=1 soft_mute=1 antenna=0 af=0",
                TunerCommandFormat.enable(driver, 98500, 1, 2, true, false, 1, true));
    }
}
