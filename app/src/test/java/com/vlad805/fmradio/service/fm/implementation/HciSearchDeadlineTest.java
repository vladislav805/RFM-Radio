package com.vlad805.fmradio.service.fm.implementation;

import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.fm.FMEventCallback;
import com.vlad805.fmradio.service.fm.RadioStatePatch;
import com.vlad805.fmradio.service.fm.communication.NativeProcessSession;
import com.vlad805.fmradio.service.fm.communication.Request;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;

import java.io.BufferedWriter;
import java.io.StringWriter;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

import static com.vlad805.fmradio.service.fm.implementation.NativeTestSupport.set;
import static org.junit.Assert.*;

public class HciSearchDeadlineTest {
    private final List<String> events = new ArrayList<>();
    private final StringWriter commands = new StringWriter();
    private final NativeTunerController controller = NativeTestSupport.controller(
            TunerDriver.HCI_QCOM,
            () -> fail("unexpected cleanup")
    );
    private final Timer timer = new Timer();
    private NativeProcessSession session;
    private FMEventCallback.Scan scan;

    private static final class Timer extends ScheduledThreadPoolExecutor {
        Runnable expire;
        long budget;
        Timer() { super(1); }

        @Override public ScheduledFuture<?> schedule(Runnable task, long delay, TimeUnit unit) {
            expire = task;
            budget = unit.toMillis(delay);
            return super.schedule(task, 1, TimeUnit.DAYS);
        }
    }

    @Before public void connect() throws Exception {
        FMEventCallback listener = (FMEventCallback) Proxy.newProxyInstance(
                getClass().getClassLoader(),
                new Class<?>[]{FMEventCallback.class, FMEventCallback.Scan.class},
                (proxy, method, args) -> { events.add(method.getName()); return null; }
        );
        controller.setEventListener(listener);
        scan = (FMEventCallback.Scan) listener;
        session = new NativeProcessSession("fake", listener, null);
        set(session, "ready", true);
        set(session, "nativeBackend", "hci_qcom");
        set(session, "writer", new BufferedWriter(commands));
        set(session, "timeoutExecutor", timer);
        set(controller, "mNativeSession", session);
    }

    @After public void close() { timer.shutdownNow(); }

    private void message(String type, long id, String data) throws Exception {
        Method receive = NativeProcessSession.class.getDeclaredMethod("handleMessage", JSONObject.class);
        receive.setAccessible(true);
        receive.invoke(
                session,
                new JSONObject() {
                    @Override public String optString(String key, String fallback) {
                        return "type".equals(key) ? type : data;
                    }
                    @Override public long optLong(String key, long fallback) { return id; }
                    @Override public JSONArray optJSONArray(String key) { return new JSONArray(); }
                }
        );
    }

    @Test public void retryAcceptsLateBandEdgeAfterMissingCancelTail() throws Exception {
        controller.hwSearch(scan);
        message("response", 1, "ok");
        controller.cancelHwSearch();
        controller.hwSearch(scan);
        assertEquals(3000, timer.budget);
        message("response", 2, "ok");
        assertTrue(commands.toString().contains("3\tsearchhw"));

        // Remaining drain + raw sends and scheduling + a valid band-edge tune.
        if (timer.budget <= 1990 + 250 + 1980) {
            timer.expire.run();
        }

        message("response", 3, "ok");
        message("search_done", 0, "");
        assertEquals(List.of("onSearchDone"), events);
    }

    @Test public void immediateCompletionCanPrecedeReply() throws Exception {
        controller.hwSearch(scan);
        message("search_done", 0, "");
        message("response", 1, "ok");
        assertEquals(List.of("onSearchDone"), events);
    }

    @Test public void cancelledStartFailureDoesNotEndQueuedRetry() throws Exception {
        controller.hwSearch(scan);
        controller.cancelHwSearch();
        controller.hwSearch(scan);
        message("search_failed", 0, "");
        message("response", 1, "failed to tune scan start frequency");
        message("search_done", 0, "");
        message("response", 2, "ok");
        message("response", 3, "ok");
        message("search_done", 0, "");
        assertEquals(List.of("onSearchDone"), events);
    }

    @Test public void cancelAlsoDisownsStartQueuedBehindAnotherCommand() throws Exception {
        session.send(new Request("jump 1", 1500));
        controller.hwSearch(scan);
        controller.cancelHwSearch();
        controller.hwSearch(scan);
        message("response", 1, "88400");
        message("search_done", 0, "");
        message("response", 2, "ok");
        message("response", 3, "ok");
        assertTrue(events.isEmpty());
        message("response", 4, "ok");
        message("search_done", 0, "");
        assertEquals(List.of("onSearchDone"), events);
    }

    @Test public void terminalBeforeTimeoutWins() throws Exception {
        controller.hwSearch(scan);
        message("search_done", 0, "");
        timer.expire.run();
        assertEquals(List.of("onSearchDone"), events);
        assertFalse(commands.toString().contains("search_cancel"));
    }

    @Test public void failedBandEdgeHasOneFailure() throws Exception {
        controller.hwSearch(scan);
        message("response", 1, "failed to tune scan start frequency");
        assertEquals(List.of("onSearchFailed"), events);
    }

    @Test public void timedOutScanCannotConsumeFollowingReplyOrReportTwice() throws Exception {
        controller.hwSearch(scan);
        session.send(new Request("jump 1", 1500).onResponse(events::add));
        timer.expire.run();
        message("response", 1, "ok");
        message("search_failed", 0, "");
        assertEquals(List.of("onSearchFailed"), events);
        assertTrue(commands.toString().contains("2\tsearch_cancel"));
        message("response", 2, "ok");
        assertEquals(1500, timer.budget);
        message("response", 3, "88400");
        assertEquals(List.of("onSearchFailed", "88400"), events);
    }

    @Test public void hciManualTuneWaitsForHardwarePatchAllowsCancelBudgetAndRetriesAfterError() throws Exception {
        // Seek up followed immediately by manual favorite 98.1 MHz.
        controller.hwSeek(1);
        message("response", 1, "ok");

        controller.setFrequency(98100);
        assertTrue(commands.toString().contains("2\tsetfreq 98100"));
        assertTrue("setfreq on HCI needs enough budget for seek cancel drain", timer.budget >= 4000);

        // Dispatch "ok" must NOT optimistically fire onFrequencyChanged before hardware confirms.
        message("response", 2, "ok");
        assertFalse(
                "HCI setFrequency must not fake frequency change on dispatch ok: " + events,
                events.contains("onFrequencyChanged")
        );

        // Error reply surfaces onError and clears duplicate-tune filter so immediate retry reaches wire.
        controller.setFrequency(98500);
        assertTrue(commands.toString().contains("3\tsetfreq 98500"));
        message("response", 3, "failed to transmit tune command");
        assertTrue("Expected onError on failed setfreq: " + events, events.contains("onError"));

        controller.setFrequency(98500);
        assertTrue(
                "Retry of failed frequency within duplicate window must reach wire:\n" + commands,
                commands.toString().contains("4\tsetfreq 98500")
        );
        message("response", 4, "ok");
    }

    @Test public void hciJumpWaitsForHardwarePatchUsesSharedBudgetAndHandlesRejectionTimeoutAndOrder() throws Exception {
        final RadioState state = new RadioState();
        state.applyStatus(TunerStatus.ENABLED);
        final RadioStatePatch initial = new RadioStatePatch();
        initial.setFrequency(99000);
        initial.setPs(" 99.0 FM");
        initial.setPi("7848");
        state.applyPatch(initial);

        final List<Integer> persisted = new ArrayList<>();
        final List<String> errors = new ArrayList<>();
        final List<Integer> directFreqCallbacks = new ArrayList<>();
        final FMEventCallback stateListener = (FMEventCallback) Proxy.newProxyInstance(
                getClass().getClassLoader(),
                new Class<?>[]{FMEventCallback.class, FMEventCallback.Scan.class},
                (proxy, method, args) -> {
                    switch (method.getName()) {
                        case "onFrequencyChanged": {
                            final int khz = (Integer) args[0];
                            directFreqCallbacks.add(khz);
                            state.applyFrequency(khz);
                            persisted.add(khz);
                            break;
                        }
                        case "onStatePatch": {
                            final RadioStatePatch patch = (RadioStatePatch) args[0];
                            state.applyPatch(patch);
                            if (patch.getFrequency() != null) {
                                persisted.add(patch.getFrequency());
                            }
                            break;
                        }
                        case "onError":
                            errors.add(String.valueOf(args[0]));
                            break;
                        default:
                            break;
                    }
                    return null;
                }
        );
        controller.setEventListener(stateListener);
        session = new NativeProcessSession("fake", stateListener, null);
        set(session, "ready", true);
        set(session, "nativeBackend", "hci_qcom");
        set(session, "writer", new BufferedWriter(commands));
        set(session, "timeoutExecutor", timer);
        set(controller, "mNativeSession", session);

        // 1. Confirmed & published at 99000: jump +1 replies 99100, then TUNE_STATUS is rejected/missing.
        //    Native emits nothing (confirmed == published == 99000); Java must NOT show or persist 99100.
        controller.jump(1);
        assertTrue(commands.toString().contains("1\tjump 1"));
        assertTrue(
                "HCI jump needs the same cancel-drain timeout budget as setfreq, got " + timer.budget,
                timer.budget >= 4000
        );
        message("response", 1, "99100");
        assertTrue("HCI jump must not call onFrequencyChanged from dispatch reply: " + directFreqCallbacks,
                directFreqCallbacks.isEmpty());
        assertEquals(99000, state.getFrequency());
        assertEquals(" 99.0 FM", state.getPs());
        assertEquals("7848", state.getPi());
        assertTrue("Java must not persist unconfirmed 99100: " + persisted, persisted.isEmpty());

        // 2. Seek -> immediate jump +1 without explicit cancel; delayed cancel fits within budget,
        //    and hardware state patch arriving AFTER reply confirms 99100 and clears stale RDS.
        controller.hwSeek(1);
        message("response", 2, "ok");
        controller.jump(1);
        assertTrue(commands.toString().contains("3\tjump 1"));
        assertTrue("HCI jump after seek needs >= 4000 ms budget, got " + timer.budget, timer.budget >= 4000);
        message("response", 3, "99100");
        assertEquals(99000, state.getFrequency());

        final RadioStatePatch confirmed99100 = new RadioStatePatch();
        confirmed99100.setFrequency(99100);
        confirmed99100.setPs("");
        confirmed99100.setPi("");
        stateListener.onStatePatch(confirmed99100);
        assertEquals(99100, state.getFrequency());
        assertEquals("", state.getPs());
        assertEquals("", state.getPi());
        assertEquals(List.of(99100), persisted);

        // 3. Hardware state patch arriving BEFORE reply (including rapid step already ahead at 99300)
        //    must not be overwritten by the earlier jump reply "99200".
        controller.jump(1);
        assertTrue(commands.toString().contains("4\tjump 1"));
        final RadioStatePatch confirmed99300 = new RadioStatePatch();
        confirmed99300.setFrequency(99300);
        stateListener.onStatePatch(confirmed99300);
        assertEquals(99300, state.getFrequency());
        message("response", 4, "99200");
        assertEquals("Reply 99200 must not overwrite newer confirmed 99300", 99300, state.getFrequency());
        assertEquals(List.of(99100, 99300), persisted);

        // 4. Error reply and request timeout surface onError without mutating confirmed frequency.
        controller.jump(1);
        assertTrue(commands.toString().contains("5\tjump 1"));
        message("response", 5, "FM receiver is not enabled");
        assertEquals(1, errors.size());
        assertEquals(99300, state.getFrequency());

        controller.jump(1);
        assertTrue(commands.toString().contains("6\tjump 1"));
        timer.expire.run();
        assertEquals(2, errors.size());
        assertEquals(99300, state.getFrequency());
    }

    @Test public void nonHciJumpPreservesBackendConfirmationPolicyAndTimeout() throws Exception {
        for (TunerDriver driver : new TunerDriver[]{
                TunerDriver.V4L2_EXYNOS,
                TunerDriver.V4L2_QCOM,
                TunerDriver.V4L2_RTC6226
        }) {
            final List<String> driverEvents = new ArrayList<>();
            final StringWriter driverWire = new StringWriter();
            final Timer driverTimer = new Timer();
            try {
                final NativeTunerController ctrl = NativeTestSupport.controller(
                        driver,
                        () -> fail("unexpected cleanup")
                );
                final FMEventCallback cb = (FMEventCallback) Proxy.newProxyInstance(
                        getClass().getClassLoader(),
                        new Class<?>[]{FMEventCallback.class},
                        (proxy, method, args) -> {
                            driverEvents.add(method.getName() + (args != null && args.length > 0 ? ":" + args[0] : ""));
                            return null;
                        }
                );
                ctrl.setEventListener(cb);
                final NativeProcessSession s = new NativeProcessSession("fake", cb, null);
                set(s, "ready", true);
                set(s, "writer", new BufferedWriter(driverWire));
                set(s, "timeoutExecutor", driverTimer);
                set(ctrl, "mNativeSession", s);

                ctrl.jump(1);
                assertEquals("Non-HCI jump should keep 1500 ms budget for " + driver, 1500L, driverTimer.budget);

                final Method receive = NativeProcessSession.class.getDeclaredMethod("handleMessage", JSONObject.class);
                receive.setAccessible(true);
                receive.invoke(s, new JSONObject() {
                    @Override public String optString(String key, String fallback) {
                        return "type".equals(key) ? "response" : "99100";
                    }
                    @Override public long optLong(String key, long fallback) { return 1L; }
                });

                if (driver == TunerDriver.V4L2_EXYNOS) {
                    assertEquals(List.of("onFrequencyChanged:99100"), driverEvents);
                } else {
                    assertTrue("Expected no direct frequency callback for " + driver + ": " + driverEvents,
                            driverEvents.isEmpty());
                }
            } finally {
                driverTimer.shutdownNow();
            }
        }
    }
}
