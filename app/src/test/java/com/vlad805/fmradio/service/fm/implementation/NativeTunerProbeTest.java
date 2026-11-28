package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.enums.TunerDriver;

import org.junit.Test;

import static org.junit.Assert.assertEquals;

public class NativeTunerProbeTest {
    @Test
    public void parseProbeOutputRecognizesSupportedBackends() {
        final NativeTunerController.ProbeResult qcom = NativeTunerController.parseProbeOutput("v4l2_qcom", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.OK, qcom.getStatus());
        assertEquals(TunerDriver.V4L2_QCOM, qcom.getDriver());

        final NativeTunerController.ProbeResult helium = NativeTunerController.parseProbeOutput("hal_helium", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.OK, helium.getStatus());
        assertEquals(TunerDriver.HAL_HELIUM, helium.getDriver());

        final NativeTunerController.ProbeResult exynos = NativeTunerController.parseProbeOutput("v4l2_exynos", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.OK, exynos.getStatus());
        assertEquals(TunerDriver.V4L2_EXYNOS, exynos.getDriver());
    }

    @Test
    public void parseProbeOutputHandlesUnsupportedAndErrors() {
        final NativeTunerController.ProbeResult unsupported = NativeTunerController.parseProbeOutput("none", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.UNSUPPORTED, unsupported.getStatus());
        assertEquals(TunerDriver.NONE, unsupported.getDriver());

        final NativeTunerController.ProbeResult denied = NativeTunerController.parseProbeOutput(null, 1);
        assertEquals(NativeTunerController.ProbeResult.Status.ROOT_DENIED, denied.getStatus());

        final NativeTunerController.ProbeResult empty = NativeTunerController.parseProbeOutput("", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.ERROR, empty.getStatus());

        final NativeTunerController.ProbeResult unknown = NativeTunerController.parseProbeOutput("weird_backend", 0);
        assertEquals(NativeTunerController.ProbeResult.Status.ERROR, unknown.getStatus());
    }
}
