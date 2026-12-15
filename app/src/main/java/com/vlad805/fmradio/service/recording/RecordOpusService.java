package com.vlad805.fmradio.service.recording;

import android.content.Context;
import androidx.annotation.Nullable;

import java.io.File;
import java.io.IOException;

public final class RecordOpusService extends RecordService {
    private final int mBitrateKbps;
    private final int mChannels;
    private OggOpusEncoder encoder;

    public RecordOpusService(
            final Context context,
            final int kHz,
            @Nullable final String pi,
            final int sampleRate,
            final int bitrateKbps,
            final int channels,
            @Nullable final RecordingListener listener
    ) {
        super(context, kHz, pi, sampleRate, listener);
        mBitrateKbps = bitrateKbps;
        mChannels = channels == 1 ? 1 : 2;
    }

    @Override
    protected String getExtension() {
        return "opus";
    }

    @Override
    protected String getMimeType() {
        return "audio/ogg";
    }

    @Override
    protected void onFileCreated() throws IOException {
        encoder = new OggOpusEncoder(getSampleRate(), mChannels, mBitrateKbps * 1000, mBufferOutStream);
    }

    @Override
    protected int writePcm(final short[] data, final int length) throws IOException {
        if (mChannels == 1) {
            final short[] mono = RecordingEncoding.downmixStereoToMono(data, length);
            return encoder.write(mono, mono.length);
        }

        return encoder.write(data, length);
    }

    @Override
    protected void onFinishRecording() throws IOException {
        mRecordLength += encoder.finish();
    }

    @Override
    protected void embedMetadata(final RecordingTarget target, final byte[] rfmBytes) throws IOException {
        final File rawOpus = target.getTemporaryFile();
        final File withTags = File.createTempFile("rfm-opus-meta-", ".opus", rawOpus.getParentFile());

        try {
            RecordingMetadataIO.embedInOggOpus(rawOpus, withTags, rfmBytes);
            target.replaceTemporaryFile(withTags);
        } catch (final IOException | RuntimeException error) {
            if (withTags.exists()) {
                //noinspection ResultOfMethodCallIgnored
                withTags.delete();
            }
            throw error;
        }
    }
}
