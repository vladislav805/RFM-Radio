package com.vlad805.fmradio.service.audio;

import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;

import org.junit.Test;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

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
                    AudioSelection.resolve(TunerDriver.HCI_QCOM, api).path()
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
                    AudioSelection.resolve(TunerDriver.HCI_QCOM, api).path()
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
                "hci_qcom"
        );
        final AudioSelection selection = AudioSelection.resolve(resolved, 31);

        assertEquals(TunerDriver.HCI_QCOM, resolved);
        assertEquals(AudioSelection.Path.QUALCOMM_ROUTED, selection.path());
    }

    @Test
    public void mediaTekRequiresPatchEvenBeforeOreo() {
        for (int api : new int[]{23, 26, 35}) {
            assertNull(AudioSelection.resolve(TunerDriver.MEDIATEK, api).pcmFormat());
            assertEquals(AudioSelection.Path.MEDIATEK_PATCH, AudioSelection.resolve(TunerDriver.MEDIATEK, api).path());
        }
    }
}
