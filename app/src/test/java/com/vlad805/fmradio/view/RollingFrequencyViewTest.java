package com.vlad805.fmradio.view;

import org.junit.Test;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

public class RollingFrequencyViewTest {
    @Test
    public void singleChangedDigitTracksRawProgressDirectly() {
        assertEquals(0f, RollingFrequencyView.computeSlotProgress(0f, 0, 1, true), 0.0001f);
        assertEquals(0.5f, RollingFrequencyView.computeSlotProgress(0.5f, 0, 1, true), 0.0001f);
        assertEquals(1f, RollingFrequencyView.computeSlotProgress(1f, 0, 1, true), 0.0001f);
    }

    @Test
    public void staggeredSlotsStartInOrderAndFinishWithinUnitInterval() {
        final float firstAtMid = RollingFrequencyView.computeSlotProgress(0.35f, 0, 4, true);
        final float lastAtMid = RollingFrequencyView.computeSlotProgress(0.35f, 3, 4, true);

        assertTrue("Least significant digit should lead earlier in the roll", firstAtMid > lastAtMid);
        assertEquals(0f, RollingFrequencyView.computeSlotProgress(0f, 3, 4, true), 0.0001f);
        assertEquals(1f, RollingFrequencyView.computeSlotProgress(1f, 0, 4, true), 0.0001f);
        assertEquals(1f, RollingFrequencyView.computeSlotProgress(1f, 3, 4, true), 0.0001f);
    }

    @Test
    public void disabledStaggerMovesAllChangedSlotsTogether() {
        final float first = RollingFrequencyView.computeSlotProgress(0.4f, 0, 4, false);
        final float last = RollingFrequencyView.computeSlotProgress(0.4f, 3, 4, false);

        assertEquals(0.4f, first, 0.0001f);
        assertEquals(0.4f, last, 0.0001f);
    }
}
