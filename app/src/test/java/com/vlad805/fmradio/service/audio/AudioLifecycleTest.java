package com.vlad805.fmradio.service.audio;

import com.vlad805.fmradio.enums.TunerDriver;

import org.junit.Test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

import static org.junit.Assert.assertEquals;

public class AudioLifecycleTest {
    @Test
    public void startsOnEnabledOnceAndStopsOnTerminalStopAcrossAllDrivers() {
        for (final TunerDriver driver : new TunerDriver[]{
                TunerDriver.V4L2_QCOM,
                TunerDriver.HCI_QCOM,
                TunerDriver.MEDIATEK,
                TunerDriver.V4L2_EXYNOS
        }) {
            final List<String> events = new ArrayList<>();
            final AudioLifecycle lifecycle = new AudioLifecycle(
                    AudioSelection.resolve(driver, 31),
                    () -> events.add("startAudio"),
                    () -> events.add("stopAudio")
            );

            events.add("enable");
            lifecycle.onEnabled();
            lifecycle.onEnabled();
            lifecycle.stop();
            lifecycle.stop();
            events.add("disable");

            assertEquals(
                    Arrays.asList("enable", "startAudio", "stopAudio", "disable"),
                    events
            );
        }
    }

    @Test
    public void stopBeforeEnabledPreventsLateStart() {
        final List<String> events = new ArrayList<>();
        final AudioLifecycle lifecycle = new AudioLifecycle(
                AudioSelection.resolve(TunerDriver.HCI_QCOM, 31),
                () -> events.add("startAudio"),
                () -> events.add("stopAudio")
        );

        lifecycle.stop();
        lifecycle.onEnabled();

        assertEquals(Collections.emptyList(), events);
    }

    @Test
    public void noneSelectionInvokesNeitherCallback() {
        final List<String> events = new ArrayList<>();
        final AudioLifecycle lifecycle = new AudioLifecycle(
                AudioSelection.resolve(TunerDriver.NONE, 31),
                () -> events.add("startAudio"),
                () -> events.add("stopAudio")
        );

        lifecycle.onEnabled();
        lifecycle.stop();

        assertEquals(Collections.emptyList(), events);
    }
}
