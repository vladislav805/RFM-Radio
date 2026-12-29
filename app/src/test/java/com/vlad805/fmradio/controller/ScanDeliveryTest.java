package com.vlad805.fmradio.controller;

import android.content.ServiceConnection;

import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.models.FavoriteStation;
import com.vlad805.fmradio.service.FMService;
import com.vlad805.fmradio.service.fm.RadioStatePatch;
import com.vlad805.fmradio.service.fm.communication.NativeProcessSession;
import com.vlad805.fmradio.service.fm.implementation.NativeTunerController;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;

import java.io.BufferedWriter;
import java.io.StringWriter;
import java.lang.reflect.Method;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.FutureTask;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

import static com.vlad805.fmradio.service.fm.implementation.NativeTestSupport.controller;
import static com.vlad805.fmradio.service.fm.implementation.NativeTestSupport.set;
import static org.junit.Assert.*;

public class ScanDeliveryTest {
    private final Thread main = Thread.currentThread();
    private final ArrayDeque<Runnable> posted = new ArrayDeque<>();
    private final List<Integer> tunes = new ArrayList<>();
    private final List<List<Integer>> writes = new ArrayList<>();
    private final ScheduledThreadPoolExecutor timer = new ScheduledThreadPoolExecutor(1);
    private final CountDownLatch accepted = new CountDownLatch(1);
    private final CountDownLatch resume = new CountDownLatch(1);
    private final FMService service = new FMService() {
        @Override protected void runOnMainThread(Runnable task) {
            if (Thread.currentThread() == main) {
                task.run();
            } else {
                pauseWorker();
                posted.add(task);
            }
        }
        @Override protected void applyFrequencyCommand(int khz) { tunes.add(khz); }
        @Override protected void updateWidget() {}
    };

    private NativeTunerController tuner;
    private NativeProcessSession session;
    private RadioClient client;
    private Screen screen;

    private void pauseWorker() {
        accepted.countDown();

        try {
            assertTrue(resume.await(3, TimeUnit.SECONDS));
        } catch (InterruptedException e) {
            throw new AssertionError(e);
        }
    }

    private final class Screen extends StationScanCoordinator {
        int progress, dismissals, failures;
        boolean visible;

        Screen(RadioClient radio) {
            super(
                    null,
                    radio,
                    new FavoriteController(
                            (FavoritesStore) java.lang.reflect.Proxy.newProxyInstance(
                                    ScanDeliveryTest.class.getClassLoader(),
                                    new Class<?>[]{FavoritesStore.class},
                                    (proxy, method, args) -> null
                            ),
                            null
                    ) {
                        @Override public void replaceCurrentListStations(List<FavoriteStation> stations) {
                            List<Integer> saved = new ArrayList<>();

                            for (FavoriteStation station : stations) saved.add(station.getFrequency());
                            writes.add(saved);
                        }
                    },
                    null
            );
        }

        @Override void showProgress() { visible = true; progress = 0; }

        @Override
        void dismissProgress() {
            if (visible) {
                dismissals++;
            }

            visible = false;
        }

        @Override void updateProgress(int count) { progress = count; }
        @Override void showFailure() { failures++; }
    }

    @Before public void connect() throws Exception {
        tuner = controller(TunerDriver.HCI_QCOM, () -> fail("unexpected cleanup"));
        tuner.setEventListener(service);
        Method create = NativeTunerController.class.getDeclaredMethod("createNativeSession");
        create.setAccessible(true);
        session = (NativeProcessSession) create.invoke(tuner);
        set(session, "ready", true);
        set(session, "nativeBackend", "hci_qcom");
        set(session, "writer", new BufferedWriter(new StringWriter()));
        set(session, "timeoutExecutor", timer);
        set(tuner, "mNativeSession", session);
        set(FMService.class, service, "mTunerDriver", tuner);
        RadioState state = new RadioState();
        state.applyStatus(TunerStatus.ENABLED);
        state.applyFrequency(88400);
        set(FMService.class, service, "mState", state);
        bindScreen();
    }

    private void bindScreen() {
        client = new RadioClient(
                new RadioClient.ServiceBinder() {
                    public boolean bind(ServiceConnection connection) { return true; }
                    public void unbind(ServiceConnection connection) {}
                },
                88400,
                null,
                new EventListener() {
                    @Override public void onSearchProgress(int count) { screen.onSearchProgress(count); }
                    @Override public void onSearchDone(int[] stations) { screen.onSearchDone(stations); }
                    @Override public void onSearchFailed() { screen.onSearchFailed(); }
                }
        );
        client.connect();
        client.onConnected(service);
        screen = new Screen(client);
    }

    @After public void close() { resume.countDown(); timer.shutdownNow(); }

    private void message(String type, int id, String data, int... stations) throws Exception {
        Method receive = NativeProcessSession.class.getDeclaredMethod("handleMessage", JSONObject.class);
        receive.setAccessible(true);
        receive.invoke(
                session,
                new JSONObject() {
                    @Override public String optString(String key, String fallback) {
                        return "type".equals(key) ? type : data;
                    }
                    @Override public int optInt(String key, int fallback) { return id; }
                    @Override public long optLong(String key, long fallback) { return id; }
                    @Override public JSONArray optJSONArray(String key) {
                        return new JSONArray() {
                            @Override public int length() { return stations.length; }
                            @Override public int optInt(int i, int fallback) { return stations[i]; }
                        };
                    }
                }
        );
    }

    private void delay(String type, Runnable whilePaused) throws Exception {
        screen.startSearch();

        if (!"response".equals(type) && !"timeout".equals(type)) {
            message("response", 1, "ok");
        }

        FutureTask<Void> worker = new FutureTask<>(() -> {
            if ("timeout".equals(type)) {
                Method timeout = NativeProcessSession.class.getDeclaredMethod("onRequestTimeout", long.class);
                timeout.setAccessible(true);
                timeout.invoke(session, 1L);
            } else {
                message(type, 1, "rejected", 91000);
            }

            return null;
        });
        new Thread(worker).start();

        try {
            assertTrue(accepted.await(3, TimeUnit.SECONDS));
            whilePaused.run();
        } finally {
            resume.countDown();
        }

        worker.get(3, TimeUnit.SECONDS);
        assertEquals(1, posted.size());
        posted.remove().run();
        assertEquals(List.of(), writes);
        assertTrue(tunes.isEmpty());
    }

    private void retry(String type) throws Exception {
        delay(type, () -> {
            screen.cancelIfActive();
            screen.startSearch();
        });
        // A timed out startup already queued a native cancellation.
        message("response", 2, "ok");
        message("response", 3, "ok");

        if ("timeout".equals(type)) {
            message("response", 4, "ok");
        }

        assertTrue(tunes.isEmpty());
        assertTrue(screen.visible);
        assertEquals(0, screen.progress);
        message("search_progress", 7, "");
        assertEquals(7, screen.progress);
        assertEquals(1, screen.dismissals);
        assertEquals(0, screen.failures);
        message("search_done", 0, "", 98200, 99700);
        message("search_done", 0, "", 95500);
        assertEquals(List.of(List.of(98200, 99700)), writes);
        assertEquals(List.of(98200), tunes);
        assertEquals(2, screen.dismissals);
    }

    @Test public void delayedDone() throws Exception { retry("search_done"); }
    @Test public void delayedProgress() throws Exception { retry("search_progress"); }
    @Test public void delayedFailure() throws Exception { retry("search_failed"); }
    @Test public void delayedRejectedReply() throws Exception { retry("response"); }
    @Test public void delayedTimeout() throws Exception { retry("timeout"); }

    @Test public void queuedFailureCannotDismissRetry() throws Exception {
        screen.startSearch();
        resume.countDown();
        FutureTask<Void> worker = new FutureTask<>(() -> {
            message("response", 1, "rejected");
            return null;
        });
        new Thread(worker).start();
        worker.get(3, TimeUnit.SECONDS);
        // The current main task can finish cancel/retry before draining its queue.
        screen.cancelIfActive();
        screen.startSearch();
        message("response", 2, "ok");
        message("response", 3, "ok");
        posted.remove().run();
        message("search_progress", 5, "");
        assertTrue(screen.visible);
        assertEquals(5, screen.progress);
        assertEquals(0, screen.failures);
    }

    @Test public void cancelWithoutRestart() throws Exception {
        delay("search_done", screen::cancelIfActive);
        assertFalse(screen.visible);
        assertEquals(1, screen.dismissals);
        assertEquals(0, screen.failures);
    }

    @Test public void detachedListenerCannotDeliverToReplacement() throws Exception {
        delay("search_done", () -> {
            client.disconnect();
            bindScreen();
            // A newly registered observer must not receive a retained scan callback.
            service.addEventListener(new EventListener() {
                @Override public void onSearchDone(int[] stations) { fail("stale result"); }
            });
        });
    }

    @Test public void emptyCompletionBeforeReplyRestoresPreviousFrequency() throws Exception {
        screen.startSearch();
        message("search_done", 0, "");
        message("response", 1, "ok");
        assertEquals(List.of(List.of()), writes);
        assertEquals(List.of(88400), tunes);
        assertEquals(1, screen.dismissals);
    }

    @Test public void irisScanStillCompletes() throws Exception {
        set(tuner, "mDriverKind", TunerDriver.V4L2_QCOM);
        set(session, "nativeBackend", "v4l2_qcom");
        screen.startSearch();
        message("response", 1, "ok");
        message("search_done", 0, "", 98900);
        assertEquals(List.of(List.of(98900)), writes);
        assertEquals(List.of(98900), tunes);
    }

    @Test public void cancelBeforeProgressRestoresPreScanFrequencyAndPreservesFavorites() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        screen.cancelIfActive();
        assertTrue(tunes.isEmpty());
        message("response", 2, "ok");
        assertEquals(List.of(88400), tunes);
        assertEquals(List.of(), writes);
        assertEquals(1, screen.dismissals);
        assertEquals(0, screen.failures);
    }

    @Test public void cancelMidSweepRestoresPreScanFrequencyAndPreservesFavorites() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        message("search_progress", 12, "");
        assertEquals(12, screen.progress);
        screen.cancelIfActive();
        message("response", 2, "ok");
        assertEquals(List.of(88400), tunes);
        assertEquals(List.of(), writes);
    }

    @Test public void failedScanRestoresPreScanFrequency() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        message("search_failed", 0, "");
        assertEquals(List.of(88400), tunes);
        assertEquals(List.of(), writes);
        assertEquals(1, screen.failures);
    }

    @Test public void cancelRestoreSupersededByNewerTune() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        screen.cancelIfActive();
        service.setFrequency(95000);
        message("response", 2, "ok");
        assertEquals(List.of(95000), tunes);
    }

    @Test public void cancelRestoreSupersededByJumpAndSpectrum() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        screen.cancelIfActive();
        service.jump(com.vlad805.fmradio.enums.Direction.UP);
        message("response", 2, "ok");
        assertTrue(tunes.isEmpty());

        screen.startSearch();
        message("response", 3, "ok");
        message("response", 4, "ok");
        screen.cancelIfActive();
        service.startSpectrum();
        message("response", 5, "ok");
        assertTrue(tunes.isEmpty());
    }

    @Test public void malformedSearchDoneDoesNotConsumeScanSlot() throws Exception {
        screen.startSearch();
        message("response", 1, "ok");
        Method receive = NativeProcessSession.class.getDeclaredMethod("handleMessage", JSONObject.class);
        receive.setAccessible(true);
        receive.invoke(
                session,
                new JSONObject() {
                    @Override public String optString(String key, String fallback) {
                        return "type".equals(key) ? "search_done" : fallback;
                    }
                    @Override public JSONArray optJSONArray(String key) {
                        return null;
                    }
                }
        );
        assertTrue(screen.visible);
        assertEquals(List.of(), writes);
        message("search_done", 0, "", 98200, 99700);
        assertEquals(List.of(List.of(98200, 99700)), writes);
        assertEquals(List.of(98200), tunes);
    }

    @Test public void fatalErrorClearsScanOwnershipAndPendingRestore() throws Exception {
        set(FMService.class, service, "mSessionActive", true);
        screen.startSearch();
        message("response", 1, "ok");
        set(FMService.class, service, "mTunerDriver", null);
        service.onStatusChanged(TunerStatus.FATAL_ERROR);
        message("search_done", 0, "", 98200);
        assertEquals(List.of(), writes);
        assertTrue(tunes.isEmpty());
    }

    @Test public void fastScanRestoreWithinDuplicateWindowReachesNativeTransport() throws Exception {
        final StringWriter wire = new StringWriter();
        set(session, "writer", new BufferedWriter(wire));
        final RadioState state = new RadioState();
        state.applyStatus(TunerStatus.ENABLED);
        state.applyFrequency(88400);
        final FMService realTuneService = new FMService() {
            @Override protected void runOnMainThread(Runnable task) {
                task.run();
            }
            @Override public void onFrequencyChanged(final int frequencyKhz) {
                state.applyFrequency(frequencyKhz);
            }
            @Override protected void updateWidget() {}
        };
        tuner.setEventListener(realTuneService);
        set(FMService.class, realTuneService, "mTunerDriver", tuner);
        set(FMService.class, realTuneService, "mSessionActive", true);
        set(FMService.class, realTuneService, "mState", state);

        // Ordinary back-to-back duplicate within 1500 ms is still suppressed.
        // HCI does not fake frequency on dispatch ok; hardware confirms via state patch.
        realTuneService.setFrequency(90600);
        assertTrue(wire.toString().contains("1\tsetfreq 90600"));
        message("response", 1, "ok");
        assertEquals(88400, state.getFrequency());
        final RadioStatePatch confirmed90600 = new RadioStatePatch();
        confirmed90600.setFrequency(90600);
        state.applyPatch(confirmed90600);
        assertEquals(90600, state.getFrequency());
        realTuneService.setFrequency(90600);
        assertFalse(wire.toString().contains("2\tsetfreq 90600"));

        // 1. Cancel within 1500 ms of original tune sends real setfreq 90600, then jump +1 -> 90700.
        realTuneService.hwSearch();
        assertTrue(wire.toString().contains("2\tsearchhw"));
        message("response", 2, "ok");
        realTuneService.cancelHwSearch();
        assertTrue(wire.toString().contains("3\tsearch_cancel"));
        message("response", 3, "ok");
        assertTrue(
                "Expected cancel restore setfreq 90600 on wire, got:\n" + wire,
                wire.toString().contains("4\tsetfreq 90600")
        );
        message("response", 4, "ok");
        realTuneService.jump(com.vlad805.fmradio.enums.Direction.UP);
        assertTrue(wire.toString().contains("5\tjump 1"));
        message("response", 5, "90700");
        assertEquals(90600, state.getFrequency());
        final RadioStatePatch confirmed90700 = new RadioStatePatch();
        confirmed90700.setFrequency(90700);
        state.applyPatch(confirmed90700);
        assertEquals(90700, state.getFrequency());

        // 2. Empty scan within 1500 ms of explicit tune sends real setfreq 90600.
        realTuneService.setFrequency(90600);
        assertTrue(wire.toString().contains("6\tsetfreq 90600"));
        message("response", 6, "ok");
        state.applyPatch(confirmed90600);
        realTuneService.hwSearch();
        assertTrue(wire.toString().contains("7\tsearchhw"));
        message("response", 7, "ok");
        message("search_done", 0, "");
        assertTrue(
                "Expected empty-scan restore setfreq 90600 on wire, got:\n" + wire,
                wire.toString().contains("8\tsetfreq 90600")
        );
        message("response", 8, "ok");

        // 3. Failed scan within 1500 ms of explicit tune sends real setfreq 90600.
        realTuneService.hwSearch();
        assertTrue(wire.toString().contains("9\tsearchhw"));
        message("response", 9, "ok");
        message("search_failed", 0, "");
        assertTrue(
                "Expected failed-scan restore setfreq 90600 on wire, got:\n" + wire,
                wire.toString().contains("10\tsetfreq 90600")
        );
        message("response", 10, "ok");
    }

    private void deliverMalformedSearchDone() throws Exception {
        Method receive = NativeProcessSession.class.getDeclaredMethod("handleMessage", JSONObject.class);
        receive.setAccessible(true);
        receive.invoke(
                session,
                new JSONObject() {
                    @Override public String optString(String key, String fallback) {
                        return "type".equals(key) ? "search_done" : fallback;
                    }
                    @Override public JSONArray optJSONArray(String key) {
                        return null;
                    }
                }
        );
    }

    @Test public void malformedSearchDoneWithoutFollowUpFailsInBoundedTime() throws Exception {
        set(session, "malformedSearchRecoveryTimeoutMs", 40L);
        resume.countDown();
        screen.startSearch();
        message("response", 1, "ok");
        deliverMalformedSearchDone();

        assertTrue(accepted.await(3, TimeUnit.SECONDS));
        final long deadline = System.currentTimeMillis() + 3000L;

        while (posted.isEmpty() && System.currentTimeMillis() < deadline) {
            Thread.sleep(5L);
        }

        assertEquals(1, posted.size());
        posted.remove().run();
        assertEquals(1, screen.failures);
        assertFalse(screen.visible);
        assertEquals(List.of(), writes);
        assertEquals(List.of(88400), tunes);
    }

    @Test public void progressCancelsMalformedRecoveryTimerForHealthyLongScan() throws Exception {
        set(session, "malformedSearchRecoveryTimeoutMs", 40L);
        resume.countDown();
        screen.startSearch();
        message("response", 1, "ok");
        deliverMalformedSearchDone();
        message("search_progress", 4, "");

        Thread.sleep(100L);
        assertTrue(posted.isEmpty());
        assertTrue(screen.visible);
        assertEquals(4, screen.progress);
        assertEquals(0, screen.failures);

        message("search_done", 0, "", 98200);
        assertEquals(List.of(List.of(98200)), writes);
        assertEquals(List.of(98200), tunes);
    }

    @Test public void malformedRecoveryTimerCannotFailCancelledOrRestartedScan() throws Exception {
        set(session, "malformedSearchRecoveryTimeoutMs", 30L);
        screen.startSearch();
        message("response", 1, "ok");
        deliverMalformedSearchDone();

        // Wait until the old timer fires and pauses inside runOnMainThread().
        assertTrue(accepted.await(3, TimeUnit.SECONDS));

        // Cancel old scan and immediately start a new scan before the stale callback drains.
        screen.cancelIfActive();
        screen.startSearch();
        message("response", 2, "ok");
        message("response", 3, "ok");

        resume.countDown();
        final long deadline = System.currentTimeMillis() + 3000L;

        while (posted.isEmpty() && System.currentTimeMillis() < deadline) {
            Thread.sleep(5L);
        }

        posted.remove().run();
        assertTrue(screen.visible);
        assertEquals(0, screen.failures);
        assertTrue(tunes.isEmpty());

        message("search_done", 0, "", 99500);
        assertEquals(List.of(List.of(99500)), writes);
        assertEquals(List.of(99500), tunes);
    }
}
