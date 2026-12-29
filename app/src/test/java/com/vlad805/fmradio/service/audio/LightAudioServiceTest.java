package com.vlad805.fmradio.service.audio;

import org.junit.Test;
import com.vlad805.fmradio.service.recording.IFMRecorder;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

import static org.junit.Assert.*;

public class LightAudioServiceTest {
    private static class Loop extends LightAudioService {
        Loop() { super(false, null, null); }

        Fake next;
        @Override Worker createWorker() { return next; }

        class Fake extends Worker {
            final CountDownLatch initializing = new CountDownLatch(1);
            final CountDownLatch ready = new CountDownLatch(1);
            final CountDownLatch reading = new CountDownLatch(1);
            final CountDownLatch resume = new CountDownLatch(1);
            final List<Integer> offsets = new ArrayList<>();
            int reads, starts, releases;
            int count = 6;
            int written = 2;
            boolean fail;

            @Override int initialize() {
                initializing.countDown();
                await(ready);

                if (fail) {
                    throw new IllegalStateException();
                }

                return 6;
            }
            @Override void begin() { starts++; }
            @Override int read(short[] data) {
                reading.countDown();
                await(resume);
                return ++reads > 1 && count > 0 ? -6 : count;
            }
            @Override int write(short[] data, int offset, int length) {
                offsets.add(offset);
                assertEquals(6 - offset, length);
                return written;
            }
            @Override void releaseDevices() { releases++; }
            void checkExit() throws InterruptedException {
                join(2000);
                assertFalse(isAlive());
                assertEquals(1, releases);
            }
        }

        Fake launch(boolean block) {
            next = new Fake();

            if (!block) {
                next.ready.countDown();
            }

            startAudio();
            return next;
        }
    }

    private static void await(CountDownLatch latch) {
        long end = System.nanoTime() + TimeUnit.SECONDS.toNanos(3);

        while (true) {
            try {
                assertTrue(latch.await(end - System.nanoTime(), TimeUnit.NANOSECONDS));
                return;
            } catch (InterruptedException ignored) {
                // Simulate native initialization or I/O ignoring interruption.
            }
        }
    }

    @Test public void stopDuringInitAndReadCannotTouchReplacement() throws Exception {
        Loop loop = new Loop();
        Loop.Fake first = loop.launch(true);
        await(first.initializing);

        loop.stopAudio();
        Loop.Fake second = loop.launch(false);
        await(second.reading);
        first.ready.countDown();
        first.checkExit();
        assertEquals(0, first.starts);
        assertTrue(loop.isAudioActive());

        loop.stopAudio();
        second.resume.countDown();
        second.checkExit();
        assertTrue(second.offsets.isEmpty());
    }

    @Test public void partialPlaybackWritesRecordEachReadOnlyOnce() throws Throwable {
        Loop loop = new Loop();
        Loop.Fake fake = loop.launch(false);
        CountDownLatch done = new CountDownLatch(1);
        List<Integer> lengths = new ArrayList<>();

        try {
            await(fake.reading);

            loop.startRecord(new IFMRecorder() {
                public void startRecord(int initialDurationMillis) {}
                public void record(short[] data, int length) { lengths.add(length); }
                public void stopRecord() { done.countDown(); }
            });
            fake.resume.countDown();
            fake.checkExit();
            await(done);
            assertEquals(Arrays.asList(0, 2, 4), fake.offsets);
            assertEquals(java.util.Collections.singletonList(6), lengths);
        } finally {
            fake.resume.countDown();

            loop.stopAudio();
        }
    }

    @Test public void terminalErrorsAndPartialStereoWrites() throws Exception {
        for (int mode = 0; mode < 5; mode++) {
            Loop loop = new Loop();
            Loop.Fake fake = loop.launch(true);
            fake.fail = mode == 0;
            fake.count = mode == 1 ? 0 : mode == 2 ? -6 : 6;
            fake.written = mode == 3 ? -3 : 2;
            fake.ready.countDown();
            fake.resume.countDown();
            fake.checkExit();
            assertFalse(loop.isAudioActive());
            assertEquals(new int[]{0, 3, 1, 1, 2}[mode], fake.reads);

            if (mode == 4) {
                assertEquals(Arrays.asList(0, 2, 4), fake.offsets);
            }
        }
    }

    @Test public void transientZeroReadsRecoverAndResetCounter() throws Exception {
        final int[] sequence = {0, 0, 6, 0, 0, 6, -6};
        final List<Integer> writtenOffsets = new ArrayList<>();
        final Loop loop = new Loop() {
            @Override Worker createWorker() {
                return new Worker() {
                    int idx;
                    @Override int initialize() { return 6; }
                    @Override void begin() {}
                    @Override int read(short[] data) { return sequence[idx++]; }
                    @Override int write(short[] data, int offset, int length) {
                        writtenOffsets.add(offset);
                        return length;
                    }
                    @Override void releaseDevices() {}
                };
            }
        };

        loop.startAudio();
        final LightAudioService.Worker worker = loop.next;
        // Wait for worker to process the full sequence and stop on final -6.
        final long deadline = System.currentTimeMillis() + 3000L;

        while (loop.isAudioActive() && System.currentTimeMillis() < deadline) {
            Thread.sleep(10L);
        }

        assertFalse(loop.isAudioActive());
        assertEquals(Arrays.asList(0, 0), writtenOffsets);
        assertNull(worker);
    }

    @Test public void delayedReleaseOfStoppedWorkerCannotDisturbReplacement() throws Exception {
        final CountDownLatch releaseEntered = new CountDownLatch(1);
        final CountDownLatch allowRelease = new CountDownLatch(1);
        final Loop loop = new Loop();
        final Loop.Fake first = loop.new Fake() {
            @Override void releaseDevices() {
                releaseEntered.countDown();
                await(allowRelease);
                super.releaseDevices();
            }
        };
        first.ready.countDown();
        loop.next = first;
        loop.startAudio();
        await(first.reading);

        loop.stopAudio();
        first.resume.countDown();
        await(releaseEntered);

        // Start replacement while first worker is still blocked in releaseDevices().
        final Loop.Fake second = loop.launch(false);
        await(second.reading);
        assertTrue(loop.isAudioActive());

        allowRelease.countDown();
        first.checkExit();
        assertTrue(loop.isAudioActive());

        loop.stopAudio();
        second.resume.countDown();
        second.checkExit();
    }
}
