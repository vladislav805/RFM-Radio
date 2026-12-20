package com.vlad805.fmradio.service.audio;

import android.content.Context;
import com.vlad805.fmradio.service.recording.IAudioRecordable;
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

/**
 * vlad805 (c) 2019
 */
public class LightAudioService extends AudioService implements IAudioRecordable {
	private Thread mThread;

	private AudioTrack mAudioTrack;
	private AudioRecord mAudioRecorder;

	private volatile boolean mIsActive = false;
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
		return mIsActive;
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
		final AudioTrack track = mAudioTrack;

		if (track == null || mAudioManager == null) {
			return;
		}

		final AudioDeviceInfo preferred = AudioOutputDevices.findOutputDevice(mAudioManager, output);
		track.setPreferredDevice(preferred);
	}

	@Override
	public void startAudio() {
		if (mIsActive) {
			return;
		}

		final AudioOutput initialOutput = resolvePlaybackStartOutput();
		mIsActive = true;
		registerAudioDeviceCallback();

		if (mUseForceUse) {
			mForceUseSink.setForceSpeaker(initialOutput == AudioOutput.SPEAKER);
		}

		notifyOutputChanged(initialOutput);
		mThread = new Thread(mReadWrite);
		mThread.start();
	}

	@Override
	public void stopAudio() {
		if (!mIsActive) {
			return;
		}

		mIsActive = false;
		unregisterAudioDeviceCallback();
		mRouteController.onPlaybackStop();

		if (mUseForceUse) {
			mForceUseSink.setForceSpeaker(false);
		}

		if (mThread != null) {
			mThread.interrupt();
		}

		closeAll();
	}

	private void closeAll() {
		mIsActive = false;
		stopRecord();
		mPcmSession.clearHistory();

		if (mAudioTrack != null) {
			mAudioTrack.release();
			mAudioTrack = null;
		}

		if (mAudioRecorder != null) {
			if (mAudioRecorder.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING) {
				mAudioRecorder.stop();
			}
			mAudioRecorder.release();
			mAudioRecorder = null;
		}
	}

	private final Runnable mReadWrite = () -> {
		final PcmFormat pcmFormat = getPcmFormat();
		final int bufferSize = AudioTrack.getMinBufferSize(
				pcmFormat.sampleRateHz(),
				AudioFormat.CHANNEL_IN_STEREO,
				AudioFormat.ENCODING_PCM_16BIT
		);

		if (bufferSize <= 0) {
			Log.e(TAG, "Invalid AudioTrack bufferSize=" + bufferSize);
			closeAll();
			return;
		}

		mAudioTrack = new AudioTrack(
				AudioManager.STREAM_MUSIC,
				pcmFormat.sampleRateHz(),
				AudioFormat.CHANNEL_OUT_STEREO,
				AudioFormat.ENCODING_PCM_16BIT,
				bufferSize,
				AudioTrack.MODE_STREAM
		);

		if (mAudioTrack.getState() != AudioTrack.STATE_INITIALIZED) {
			Log.e(TAG, "AudioTrack init failed, state=" + mAudioTrack.getState());
			closeAll();
			return;
		}

		applyTrackRoute(getOutput());

		mAudioRecorder = getAudioRecorder();
		if (mAudioRecorder == null) {
			Log.e(TAG, "AudioRecord init failed: recorder is null");
			closeAll();
			return;
		}

		if (mAudioRecorder.getState() != AudioRecord.STATE_INITIALIZED) {
			Log.e(TAG, "AudioRecord init failed, state=" + mAudioRecorder.getState());
			closeAll();
			return;
		}

		if (!pcmFormat.matches(mAudioRecorder.getSampleRate(), mAudioRecorder.getChannelCount())) {
			Log.e(TAG, "AudioRecord format mismatch: rate=" + mAudioRecorder.getSampleRate()
					+ " channels=" + mAudioRecorder.getChannelCount());
			closeAll();
			return;
		}

		try {
			mAudioRecorder.startRecording();
		} catch (Throwable t) {
			Log.e(TAG, "AudioRecord.startRecording failed", t);
			closeAll();
			return;
		}
		mAudioTrack.play();

		int bytes;
		final short[] buffer = new short[bufferSize];

		while (mIsActive) {
			bytes = mAudioRecorder.read(buffer, 0, bufferSize);
			if (bytes <= 0) {
				Log.w(TAG, "AudioRecord.read returned " + bytes);
				continue;
			}

			if (mIsActive) {
				mPcmSession.append(buffer, bytes);
				mAudioTrack.write(buffer, 0, bytes);
			}
		}
	};

	@Override
	public void startRecord(final IFMRecorder recorder) throws RecordError {
		mPcmSession.start(recorder);
	}

	@Override
	public void stopRecord() {
		mPcmSession.stopAsync();
		applyPendingPreRollSeconds();
	}
}
