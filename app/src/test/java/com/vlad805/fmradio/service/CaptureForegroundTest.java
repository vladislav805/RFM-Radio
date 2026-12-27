package com.vlad805.fmradio.service;

import com.vlad805.fmradio.RFMApplication;
import com.vlad805.fmradio.service.fm.RecordError;
import org.junit.Test;

import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.Assert.*;

public class CaptureForegroundTest {
    @Test public void requestEligibilityAndType() {
        assertTrue(FMService.canOpenCapture(29, false, false));
        assertFalse(FMService.canOpenCapture(34, false, false));
        assertTrue(FMService.canOpenCapture(34, false, true));
        assertTrue(FMService.canOpenCapture(34, true, false));
        assertEquals(0, FMService.foregroundType(28, true));
        assertEquals(2, FMService.foregroundType(29, true));
        assertEquals(2, FMService.foregroundType(34, false));
        assertEquals(130, FMService.foregroundType(34, true));
    }

    @Test public void recordErrorDistinguishesDeferredCapture() {
        assertFalse(new RecordError("HAL error").isCaptureDeferred());
        assertTrue(RecordError.captureDeferred("Open RFM Radio to start FM capture").isCaptureDeferred());
    }

    @Test public void visibilityListenerFiresOnlyOnZeroToOneTransition() throws Exception {
        final RFMApplication app = new RFMApplication();
        final AtomicInteger becameVisibleCount = new AtomicInteger();
        final RFMApplication.VisibilityListener listener = becameVisibleCount::incrementAndGet;
        app.addVisibilityListener(listener);

        final java.lang.reflect.Method started = RFMApplication.class.getDeclaredMethod("notifyActivityStarted");
        final java.lang.reflect.Method stopped = RFMApplication.class.getDeclaredMethod("notifyActivityStopped");
        started.setAccessible(true);
        stopped.setAccessible(true);

        assertFalse(app.hasVisibleActivity());
        started.invoke(app);
        assertTrue(app.hasVisibleActivity());
        assertEquals(1, becameVisibleCount.get());

        // Second activity starting (1 -> 2) does not re-trigger visibility transition.
        started.invoke(app);
        assertEquals(1, becameVisibleCount.get());

        stopped.invoke(app);
        assertTrue(app.hasVisibleActivity());
        stopped.invoke(app);
        assertFalse(app.hasVisibleActivity());

        // Extra stop is safely clamped at zero.
        stopped.invoke(app);
        assertFalse(app.hasVisibleActivity());

        // Returning to foreground (0 -> 1) notifies again.
        started.invoke(app);
        assertEquals(2, becameVisibleCount.get());

        app.removeVisibilityListener(listener);
        stopped.invoke(app);
        started.invoke(app);
        assertEquals(2, becameVisibleCount.get());
    }
}
