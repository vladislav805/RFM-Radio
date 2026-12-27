package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.fm.FMEventCallback;
import com.vlad805.fmradio.service.fm.communication.NativeProcessSession;

import org.junit.Test;

import java.io.BufferedWriter;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.StringWriter;
import java.lang.reflect.Proxy;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

import static com.vlad805.fmradio.service.fm.implementation.NativeTestSupport.set;
import static org.junit.Assert.*;

public class NativeHelperStopTest {
    @Test public void failedStopCannotCleanUpReplacement() throws Exception {
        restartWhileStopping(false);
    }

    @Test public void normalStopLeavesReplacementUsable() throws Exception {
        restartWhileStopping(true);
    }

    private void restartWhileStopping(boolean success) throws Exception {
        AtomicInteger cleanups = new AtomicInteger();
        AtomicInteger events = new AtomicInteger();
        NativeTunerController controller = NativeTestSupport.controller(
                TunerDriver.HCI_QCOM,
                cleanups::incrementAndGet
        );
        FMEventCallback listener = (FMEventCallback) Proxy.newProxyInstance(
                getClass().getClassLoader(),
                new Class<?>[]{FMEventCallback.class},
                (proxy, method, args) -> { events.incrementAndGet(); return null; }
        );
        controller.setEventListener(listener);
        NativeProcessSession old = new NativeProcessSession("old", listener, null);
        NativeProcessSession next = new NativeProcessSession("next", listener, null);
        StringWriter commands = new StringWriter();
        set(next, "ready", true);
        set(next, "writer", new BufferedWriter(commands));
        // Simulate the existing-stop branch. No launcher, root command or signal is used.
        BlockedExit process = new BlockedExit(success);
        set(old, "process", process);
        set(old, "stopping", true);
        set(controller, "mNativeSession", old);
        controller.kill();

        try {
            assertTrue(process.entered.await(3, TimeUnit.SECONDS));
            set(controller, "mNativeSession", next);
        } finally {
            process.release.countDown();

            if (process.worker != null) {
                process.worker.join(3000);
            }
        }

        assertFalse(process.worker.isAlive());

        if (process.failure != null) {
            throw new AssertionError("Stop worker failed", process.failure);
        }

        ScheduledThreadPoolExecutor timer = new ScheduledThreadPoolExecutor(1);

        try {
            set(next, "timeoutExecutor", timer);
            controller.jump(1);
        } finally {
            timer.shutdownNow();
        }

        assertTrue(commands.toString().contains("jump 1"));
        assertEquals("Detached stop attempted name-based cleanup", 0, cleanups.get());
        assertEquals(0, events.get());
    }

    private static final class BlockedExit extends Process {
        final CountDownLatch entered = new CountDownLatch(1);
        final CountDownLatch release = new CountDownLatch(1);
        final boolean success;
        volatile Thread worker;
        volatile Throwable failure;

        BlockedExit(boolean success) { this.success = success; }

        @Override public int exitValue() {
            worker = Thread.currentThread();
            worker.setUncaughtExceptionHandler((thread, error) -> failure = error);
            entered.countDown();

            try {
                if (!release.await(3, TimeUnit.SECONDS)) {
                    throw new AssertionError("stop not released");
                }
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }

            if (success) {
                return 0;
            }

            // End the bounded exit wait immediately while the fake process is still alive.
            worker.interrupt();
            throw new IllegalThreadStateException();
        }

        @Override public int waitFor() { throw new AssertionError(); }
        @Override public void destroy() { throw new AssertionError(); }
        @Override public OutputStream getOutputStream() { throw new AssertionError(); }
        @Override public InputStream getInputStream() { throw new AssertionError(); }
        @Override public InputStream getErrorStream() { throw new AssertionError(); }
    }
}
