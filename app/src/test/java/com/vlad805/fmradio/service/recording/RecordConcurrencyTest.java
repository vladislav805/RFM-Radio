package com.vlad805.fmradio.service.recording;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.*;

import static org.junit.Assert.*;

public class RecordConcurrencyTest {
    @Rule public TemporaryFolder files = new TemporaryFolder();

    private static final RdsSnapshot INITIAL = new RdsSnapshot(102400, "First", "", "7709", null);
    private static final RdsSnapshot LIVE = new RdsSnapshot(102400, "Live", "Song", "7709", null);

    private class Encoder extends RecordService {
        final CountDownLatch entered = new CountDownLatch(1);
        final CountDownLatch release = new CountDownLatch(1);
        final File output = new File(files.getRoot(), "out");
        final short[] samples;
        int count;
        boolean fail;
        RfmMetadata metadata;

        Encoder() {
            this(null, 104);
        }

        Encoder(final RecordingListener listener, final int capacity) {
            super(null, 102400, null, 10, listener);
            samples = new short[capacity];
        }

        @Override RecordingTarget createTarget() {
            return new RecordingTarget(null, new File(files.getRoot(), "temp"), output, "", "out", "", "");
        }

        protected String getExtension() { return "wav"; }
        protected String getMimeType() { return "audio/wav"; }
        protected void onFileCreated() {}
        protected void onFinishRecording() { recordRds(0, LIVE); }
        protected void embedMetadata(RecordingTarget target, byte[] data) throws IOException {
            metadata = RfmMetadataCodec.decode(data);
        }

        protected int writePcm(short[] data, int length) throws IOException {
            entered.countDown();

            try {
                if (!release.await(5, TimeUnit.SECONDS) || fail) {
                    throw new IOException();
                }
            } catch (InterruptedException e) {
                throw new IOException(e);
            }

            System.arraycopy(data, 0, samples, count, length);
            count += length;
            return 0;
        }
    }

    @Test
    public void progressUsesAcceptedFramesEvenWhenChunksArriveInABurst() throws Throwable {
        final List<Integer> seconds = new ArrayList<>();
        final RecordingListener listener = new RecordingListener() {
            @Override
            public void onRecordingStarted(final int duration, final int size, final String path) {
                seconds.add(duration);
            }

            @Override
            public void onRecordingProgress(final int duration, final int size, final String path) {
                seconds.add(duration);
            }

            @Override
            public void onRecordingCompleted(final RecordingResult result) {
                assertEquals(7, result.getDurationSeconds());
            }

            @Override
            public void onRecordingFailed(final Throwable error) {
                throw new AssertionError(error);
            }
        };

        final Encoder encoder = new Encoder(listener, 144);
        encoder.release.countDown();
        encoder.startRecord(5000);

        try {
            // At 10 stereo frames per second the history accounts for 100 samples.
            encoder.record(new short[100], 100);
            encoder.record(new short[18], 18);
            assertEquals(Arrays.asList(5), seconds);
            encoder.record(new short[2], 2);
            encoder.record(new short[24], 24);
            assertEquals(Arrays.asList(5, 6, 7), seconds);
        } finally {
            encoder.stopRecord();
        }
    }

    @Test public void metadataAndCaptureContinueDuringEncoding() throws Throwable {
        for (int seconds : new int[]{0, 5}) {
            PcmRecorderSession session = new PcmRecorderSession(10, 2, seconds);
            Encoder encoder = new Encoder();
            ExecutorService executor = Executors.newSingleThreadExecutor();
            short[] numbered = new short[104];

            for (short i = 0; i < numbered.length; ++i) numbered[i] = i;

            try {
                session.updateRds(INITIAL);

                if (seconds > 0) {
                    session.append(numbered, 100);
                }

                session.start(encoder);

                if (seconds == 0) {
                    session.append(numbered, 100);
                }

                assertTrue(encoder.entered.await(2, TimeUnit.SECONDS));
                executor.submit(() -> {
                    session.updateRds(RdsSnapshot.EMPTY);
                    session.updateRds(LIVE);
                    session.append(new short[]{100, 101, 102, 103}, 4);
                }).get(2, TimeUnit.SECONDS);
            } finally {
                encoder.release.countDown();
                executor.shutdownNow();
                session.stop();
            }

            assertEquals(104, encoder.count);
            assertArrayEquals(numbered, encoder.samples);
            assertEquals(2, encoder.metadata.getEvents().size());
            assertEquals(INITIAL, encoder.metadata.getEventAt(4999).getSnapshot());
            assertEquals(LIVE, encoder.metadata.getEventAt(5000).getSnapshot());
            assertTrue(encoder.output.delete());
        }
    }

    @Test public void writeErrorAbortsPublication() throws Throwable {
        Encoder encoder = new Encoder();
        encoder.fail = true;
        encoder.release.countDown();
        encoder.startRecord(0);
        encoder.record(new short[2], 2);
        encoder.recordRds(0, LIVE);
        encoder.stopRecord();
        assertFalse(encoder.output.exists());
        assertNull(encoder.metadata);
        assertEquals(RecordService.State.DONE, encoder.getState());
    }
}
