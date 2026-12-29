package com.vlad805.fmradio.service.audio;

import android.content.Context;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.util.Log;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.helper.Audio;
import com.vlad805.fmradio.service.fm.RecordError;
import com.vlad805.fmradio.service.recording.IFMRecorder;
import com.vlad805.fmradio.service.recording.PcmFormat;
import com.vlad805.fmradio.service.recording.PcmRecorderSession;

/**
 * vlad805 (c) 2019
 */
public class LightAudioService extends AudioService {
	private volatile Worker mWorker;
	private final boolean mUseForceUse;
	private final Runnable mRefreshAudioRoute;
	private final QualcommRoutedAudio.ForceUseSink mForceUseSink;

	public LightAudioService(final Context context) {
		this(context, true, () -> {});
	}

	public LightAudioService(
			final Context context,
			final boolean useForceUse,
			final Runnable refreshAudioRoute
	) {
		super(context);
		mUseForceUse = useForceUse;
		mRefreshAudioRoute = refreshAudioRoute != null ? refreshAudioRoute : () -> {};
		mForceUseSink = new QualcommRoutedAudio.ForceUseSink() {
			@Override
			public boolean isForceSpeakerNow() {
				return Audio.isForceSpeakerNow();
			}

			@Override
			public Boolean queryForceSpeakerState() {
				return Audio.queryForceSpeakerState();
			}

			@Override
			public void setForceSpeaker(final boolean enabled) {
				Audio.toggleThroughSpeaker(enabled);
			}
		};
	}

	LightAudioService(
			final boolean useForceUse,
			final Runnable refreshAudioRoute,
			final QualcommRoutedAudio.ForceUseSink forceUseSink
	) {
		super(
				null,
				0,
				AudioRouteController.DisconnectBehavior.STOP_PLAYBACK,
				() -> new AudioRouteController.ConnectedDevices(true, false)
		);
		mUseForceUse = useForceUse;
		mRefreshAudioRoute = refreshAudioRoute != null ? refreshAudioRoute : () -> {};
		mForceUseSink = forceUseSink;
	}

	@Override
	public PcmFormat getPcmFormat() {
		return PcmFormat.PCM16_STEREO_44100;
	}

	@Override
	protected boolean isAudioActive() {
		return mWorker != null;
	}

	@Override
	protected boolean applyAudioOutput(
			@NonNull final AudioOutput target,
			@Nullable final AudioOutput previous
	) {
		if (target == AudioOutput.BLUETOOTH && AudioOutputDevices.findBluetoothOutputDevice(mAudioManager) == null) {
			return false;
		}

		applyTrackRoute(target);
		mRefreshAudioRoute.run();

		if (mUseForceUse) {
			mForceUseSink.setForceSpeaker(target == AudioOutput.SPEAKER);
		}

		return true;
	}

	private void applyTrackRoute(@NonNull final AudioOutput output) {
		final Worker worker = mWorker;

		if (worker != null) {
			worker.route(output);
		}
	}

	@Override
	public synchronized void startAudio() {
		if (mWorker != null) {
			return;
		}
		final AudioOutput initialOutput = resolvePlaybackStartOutput();
		final Worker worker = createWorker();
		mWorker = worker;

		try {
			registerAudioDeviceCallback();

			if (mUseForceUse) {
				mForceUseSink.setForceSpeaker(initialOutput == AudioOutput.SPEAKER);
			}

			notifyOutputChanged(initialOutput);
			worker.start();
		} catch (RuntimeException error) {
			stopAudio();
			throw error;
		}
	}

	@Override
	public synchronized void stopAudio() {
		final Worker worker = mWorker;

		if (worker == null) {
			return;
		}

		mWorker = null;
		worker.interrupt();
		// Native stop unblocks read/write. Only the worker releases its objects.
		final PcmRecorderSession session = mPcmSession;
		mPcmSession = createPcmSession(mPreRollSeconds);
		applyPendingPreRollSeconds();
		new Thread(() -> {
			worker.unblock();
			session.stopAsync();
			session.clearHistory();
		}, "FmLoopbackStop").start();
		unregisterAudioDeviceCallback();
		mRouteController.onPlaybackStop();

		if (mUseForceUse) {
			mForceUseSink.setForceSpeaker(false);
		}
	}

	Worker createWorker() {
		return new Worker();
	}

	class Worker extends Thread {
		private AudioTrack track;
		private AudioRecord input;
		private volatile boolean published;

		Worker() {
			super("FmLoopback");
		}

		int initialize() {
			final PcmFormat format = getPcmFormat();
			final int size = AudioTrack.getMinBufferSize(
					format.sampleRateHz(),
					AudioFormat.CHANNEL_OUT_STEREO,
					AudioFormat.ENCODING_PCM_16BIT
			);

			if (size <= 0) {
				throw new IllegalStateException("Invalid playback buffer");
			}

			track = new AudioTrack(
					AudioManager.STREAM_MUSIC,
					format.sampleRateHz(),
					AudioFormat.CHANNEL_OUT_STEREO,
					AudioFormat.ENCODING_PCM_16BIT,
					size,
					AudioTrack.MODE_STREAM
			);

			if (track.getState() != AudioTrack.STATE_INITIALIZED || mWorker != this) {
				throw new IllegalStateException("Playback initialization failed or cancelled");
			}

			input = getAudioRecorder();

			if (input == null || !format.matches(input.getSampleRate(), input.getChannelCount())) {
				throw new IllegalStateException("Invalid FM input");
			}

			return size;
		}

		synchronized void route(AudioOutput output) {
			if (published && mAudioManager != null) {
				final AudioDeviceInfo device = AudioOutputDevices.findOutputDevice(mAudioManager, output);
				track.setPreferredDevice(device);
			}
		}

		void begin() {
			route(getOutput());

			if (mWorker != this) {
				return;
			}

			input.startRecording();

			if (input.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) {
				throw new IllegalStateException("FM input did not start");
			}

			if (mWorker == this) {
				track.play();
			}
		}

		synchronized void unblock() {
			if (!published) {
				return;
			}

			published = false;

			try {
				if (input != null) {
					input.stop();
				}
			} catch (RuntimeException error) {
				Log.w(TAG, "Cannot stop FM input", error);
			}

			try {
				if (track != null) {
					track.pause();
				}
			} catch (RuntimeException error) {
				Log.w(TAG, "Cannot pause playback", error);
			}
		}

		void releaseDevices() {
			try {
				if (input != null) {
					input.release();
				}
			} finally {
				if (track != null) {
					track.release();
				}
			}
		}

		int read(short[] data) {
			return input.read(data, 0, data.length);
		}

		int write(short[] data, int offset, int length) {
			return track.write(data, offset, length);
		}

		@Override
		public void run() {
			try {
				final short[] data = new short[initialize()];

				synchronized (LightAudioService.this) {
					if (mWorker != this) {
						return;
					}

					published = true;
				}

				synchronized (this) {
					if (!published || mWorker != this) {
						return;
					}

					begin();
				}

				int emptyReads = 0;

				while (mWorker == this) {
					final int count = read(data);

					if (count == 0 && ++emptyReads < 3) {
						continue;
					}

					if (count <= 0 || count > data.length || count % 2 != 0) {
						throw new IllegalStateException("FM read failed: " + count);
					}

					emptyReads = 0;
					final PcmRecorderSession session = mPcmSession;

					if (mWorker != this) {
						return;
					}

					session.append(data, count);

					for (int offset = 0; offset < count && mWorker == this;) {
						final int n = write(data, offset, count - offset);

						if (n <= 0 || n > count - offset || n % 2 != 0) {
							throw new IllegalStateException("Playback write failed: " + n);
						}

						offset += n;
					}
				}
			} catch (RuntimeException error) {
				synchronized (LightAudioService.this) {
					if (mWorker == this) {
						Log.e(TAG, "FM loopback failed", error);
						mPcmSession.failAsync(error);
						stopAudio();
					}
				}
			} finally {
				unblock();
				releaseDevices();
			}
		}
	}

	@Override
	public synchronized void startRecord(final IFMRecorder recorder) throws RecordError {
		if (mWorker == null) {
			throw new RecordError("FM input is not active");
		}

		mPcmSession.start(recorder);
	}

	@Override
	public synchronized void stopRecord() {
		mPcmSession.stopAsync();
		applyPendingPreRollSeconds();
	}
}
