package com.vlad805.fmradio.service.audio;

import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

public class AudioSelectionTest {
    @Test
    public void resolvesMatrixAcrossSupportedApiLevels() {
        final int[] legacyApis = {23, 25};
        for (final int api : legacyApis) {
            assertEquals(
                    AudioSelection.Path.PCM_LOOPBACK,
                    AudioSelection.resolve(TunerDriver.V4L2_QCOM, api).path()
            );
            assertEquals(
                    AudioSelection.Path.PCM_LOOPBACK,
                    AudioSelection.resolve(TunerDriver.HAL_HELIUM, api).path()
            );
            assertEquals(
                    AudioSelection.Path.NONE,
                    AudioSelection.resolve(TunerDriver.NONE, api).path()
            );
        }

        final int[] routedApis = {26, 31};
        for (final int api : routedApis) {
            assertEquals(
                    AudioSelection.Path.QUALCOMM_ROUTED,
                    AudioSelection.resolve(TunerDriver.V4L2_QCOM, api).path()
            );
            assertEquals(
                    AudioSelection.Path.QUALCOMM_ROUTED,
                    AudioSelection.resolve(TunerDriver.HAL_HELIUM, api).path()
            );
            assertEquals(
                    AudioSelection.Path.SAMSUNG_ROUTED,
                    AudioSelection.resolve(TunerDriver.V4L2_EXYNOS, api).path()
            );
            assertEquals(
                    AudioSelection.Path.NONE,
                    AudioSelection.resolve(TunerDriver.NONE, api).path()
            );
        }
    }

    @Test
    public void provisionalV4l2OverriddenByHeliumSelectsQualcommRouted() {
        final TunerDriver resolved = TunerDriverDetector.resolveNativeBackend(
                TunerDriver.V4L2_QCOM,
                "hal_helium"
        );
        final AudioSelection selection = AudioSelection.resolve(resolved, 31);

        assertEquals(TunerDriver.HAL_HELIUM, resolved);
        assertEquals(AudioSelection.Path.QUALCOMM_ROUTED, selection.path());
    }
}
