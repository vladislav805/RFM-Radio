package com.vlad805.fmradio.view;

import com.vlad805.fmradio.enums.RdsCtDisplayMode;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

public class RadioUIViewCtFormatTest {
    @Test
    public void formatsClockTimeAccordingToDisplayMode() {
        final String wireCt = "2026-12-15 23:38:00";

        assertEquals("", RadioUIView.formatClockTimeForDisplay(wireCt, RdsCtDisplayMode.HIDDEN));
        assertEquals("23:38", RadioUIView.formatClockTimeForDisplay(wireCt, RdsCtDisplayMode.TIME_ONLY));
        assertEquals("15.12.2026 23:38", RadioUIView.formatClockTimeForDisplay(wireCt, RdsCtDisplayMode.FULL));
    }

    @Test
    public void handlesEmptyAndNullClockTime() {
        assertEquals("", RadioUIView.formatClockTimeForDisplay(null, RdsCtDisplayMode.TIME_ONLY));
        assertEquals("", RadioUIView.formatClockTimeForDisplay("   ", RdsCtDisplayMode.FULL));
    }

    @Test
    public void parsesPreferenceValuesWithTimeOnlyFallback() {
        assertEquals(RdsCtDisplayMode.HIDDEN, RdsCtDisplayMode.fromPreferenceValue("hidden"));
        assertEquals(RdsCtDisplayMode.TIME_ONLY, RdsCtDisplayMode.fromPreferenceValue("time"));
        assertEquals(RdsCtDisplayMode.FULL, RdsCtDisplayMode.fromPreferenceValue("FULL"));
        assertEquals(RdsCtDisplayMode.TIME_ONLY, RdsCtDisplayMode.fromPreferenceValue("unknown"));
        assertEquals(RdsCtDisplayMode.TIME_ONLY, RdsCtDisplayMode.fromPreferenceValue(null));
    }
}
