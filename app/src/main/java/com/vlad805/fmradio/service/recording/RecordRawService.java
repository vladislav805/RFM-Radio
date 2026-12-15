package com.vlad805.fmradio.service.recording;

import android.content.Context;
import androidx.annotation.Nullable;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;

/**
 * Record WAV audiofile without compression
 * vlad805 (c) 2020
 */
public class RecordRawService extends RecordService implements IFMRecorder {
	private final int mChannels;

	/**
	 * @param context Context
	 * @param kHz Current frequency in kHz
	 * @param pi Initial RDS PI
	 * @param sampleRate PCM sample rate in Hz
	 * @param channels Output channel count (1=mono, 2=stereo)
	 */
	public RecordRawService(
			final Context context,
			final int kHz,
			@Nullable final String pi,
			final int sampleRate,
			final int channels,
			@Nullable final RecordingListener listener
	) {
		super(context, kHz, pi, sampleRate, listener);
		mChannels = channels == 1 ? 1 : 2;
	}

	@Override
	protected String getExtension() {
		return "wav";
	}

	@Override
	protected String getMimeType() {
		return "audio/wav";
	}

	/**
	 * When recording is being started, we can write header of WAV file
	 */
	@Override
	protected void onFileCreated() {
		writeWavHeader();
	}

	/**
	 * Simple copy data
	 * @param data New data
	 * @param length Length of data
	 * @param encoded Pointer to byte array of encoded data (output)
     */
	@Override
	protected int writePcm(final short[] data, final int length) throws IOException {
		final short[] samples = mChannels == 1
				? RecordingEncoding.downmixStereoToMono(data, length)
				: data;
		final int count = mChannels == 1 ? samples.length : length;
		final byte[] encoded = new byte[2 * count];

		for (int i = 0; i < count; ++i) {
			final short s = samples[i];
			encoded[2 * i] = (byte) (s & 0xff);
			encoded[2 * i + 1] = (byte) ((s >> 8) & 0xff);
		}

		mBufferOutStream.write(encoded);
		return encoded.length;
	}

	/**
	 * When recording is finished, rewrite header of WAV (replace track duration)
	 */
	@Override
	protected void onFinishRecording() {
		writeFinal();
	}

	@Override
	protected void embedMetadata(final RecordingTarget target, final byte[] rfmBytes) throws IOException {
		RecordingMetadataIO.writeWavChunk(target.getTemporaryFile(), mRecordLength, rfmBytes);
	}

	/**
	 * Write bytes to buffer
	 * @param buffer Buffer
	 * @param index Offset
	 * @param bytes Length
	 * @param value Value
	 */
	private void writeBytes(byte[] buffer, int index, int bytes, int value) {
		if (bytes > 0) {
			buffer[index] = (byte) (value & 0xff);
		}
		if (bytes > 1) {
			buffer[index + 1] = (byte) ((value >> 8) & 0xff);
		}
		if (bytes > 2) {
			buffer[index + 2] = (byte) ((value >> 16) & 0xff);
		}
		if (bytes > 3) {
			buffer[index + 3] = (byte) ((value >> 24) & 0xff);
		}
	}

	/**
	 * Write WAV header data
	 *  0… 3 (4 bytes) chunkId
	 *                 ASCII symbols «RIFF» = 0x52494646. Beginning of RIFF-chunk.
	 *  4… 7 (4 bytes) chunkSize
	 *                 This is the remaining chain size starting at this position.
	 *                 In other words, this is the fileSize-8, that is, the chunkId
	 *                 and chunkSize fields are excluded.
	 *  8…11 (4 bytes) format
	 *                 Contains «WAVE» = 0x57415645
	 * 12…15 (4 bytes) subchunk1Id
	 * 	               Contains "fmt " = 0x666d7420
	 * 16…19 (4 bytes) subchunk1Size
	 * 	               16 for PCM format. This is the remaining size of the chain,
	 * 	               starting from this position.
	 * 20…21 (2 bytes) audioFormat
	 *                Audio format, list of acceptable formats.
	 * 	               For PCM = 1 (i.e., linear quantization).
	 * 	               Values other than 1 indicate some compression format.
	 * 22…23 (2 bytes) numChannels
	 * 	               The number of channels. Mono = 1, Stereo = 2, etc.
	 * 24…27 (4 bytes) sampleRate
	 * 	               Sampling rate. 8000 Hz, 44100 Hz, etc.
	 * 28…31 (4 bytes) byteRate
	 * 	               The number of bytes transferred per second of playback.
	 * 32…33 (2 bytes) blockAlign
	 * 	               The number of bytes for one sample, including all channels.
	 * 34…35 (2 bytes) bitsPerSample
	 *                 The number of bits in the sample. The so-called "depth" or
	 *                 sound accuracy. 8 bits, 16 bits, etc.
	 * 36…39 (4 bytes) subchunk2Id
	 * 	               Contains «data» = 0x64617461
	 * 40…43 (4 bytes) subchunk2Size
	 *                 The number of bytes in the data area.
	 * 44…   (N bytes) data
	 * 	               WAV data
	 */
	private void writeWavHeader() {
		byte[] header = stringToByteArray("RIFF....WAVEfmt sc1safncsamrbytrbabsdatasc2s");

		writeBytes(header, 4, 4, mRecordLength + 36);
		writeBytes(header, 16, 4, 16);
		writeBytes(header, 20, 2, 1);
		writeBytes(header, 22, 2, mChannels); // channels
		writeBytes(header, 24, 4, getSampleRate()); // sample rate
		writeBytes(header, 28, 4, (getSampleRate() * mChannels) * 2); // (sample rate * channels) * 2
		writeBytes(header, 32, 2, mChannels * 2); // channels * 2
		writeBytes(header, 34, 2, 16);
		writeBytes(header, 40, 4, mRecordLength);

		try {
			mBufferOutStream.write(header);
		} catch (Throwable e) {
			e.printStackTrace();
		}
	}

	/**
	 * Returns string as byte array
	 * @param s Input string
	 * @return Byte array
	 */
	public static byte[] stringToByteArray(final String s) {
		char[] buffer = s.toCharArray();
		byte[] content = new byte[buffer.length];
		for (int i = 0; i < content.length; i++) {
			content[i] = (byte) buffer[i];
		}
		return content;
	}

	/**
	 * Update header WAV
	 */
	private void writeFinal() {
		try {
			mBufferOutStream.flush();

			final FileChannel channel = getRecordingChannel();
			if (channel == null) {
				return;
			}

			final byte[] buffer = new byte[4];

			writeBytes(buffer, 0, 4, mRecordLength + 36);
			channel.position(4);
			channel.write(ByteBuffer.wrap(buffer));

			writeBytes(buffer, 0, 4, mRecordLength);
			channel.position(40);
			channel.write(ByteBuffer.wrap(buffer));
		} catch (Throwable e) {
			e.printStackTrace();
		}
	}
}
