package com.vlad805.fmradio.service;

import org.junit.Test;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

public class FMServiceAutoAfTest {
    @Test
    public void keepsAutoAfOffWhenMainSettingIsDisabled() {
        assertFalse(FMService.resolveEffectiveAutoAf(false, false, false));
        assertFalse(FMService.resolveEffectiveAutoAf(false, false, true));
        assertFalse(FMService.resolveEffectiveAutoAf(false, true, false));
        assertFalse(FMService.resolveEffectiveAutoAf(false, true, true));
    }

    @Test
    public void suppressesAutoAfOnlyWhileRecordingAndSuppressionEnabled() {
        assertTrue(FMService.resolveEffectiveAutoAf(true, false, true));
        assertTrue(FMService.resolveEffectiveAutoAf(true, false, false));
        assertTrue(FMService.resolveEffectiveAutoAf(true, true, false));
        assertFalse(FMService.resolveEffectiveAutoAf(true, true, true));
    }
}
