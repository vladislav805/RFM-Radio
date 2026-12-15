package com.vlad805.fmradio.service.audio;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.service.recording.IAudioRecordable;
import com.vlad805.fmradio.service.recording.PcmFormat;
import com.vlad805.fmradio.service.recording.PcmRecorderSession;
import com.vlad805.fmradio.service.recording.RdsSnapshot;
import static com.vlad805.fmradio.Utils.sleep;

/**
 * Audio service records sound from
 * a specific source (unavailable for playback through speakers) and outputs it
 * to a regular audio output (headphones or speaker).
 * vlad805 (c) 2019
 */
public abstract class AudioService implements IAudioRecordable {
	protected final AudioManager mAudioManager;

	protected int mSampleRate = 44100; // Default = 8000 (Max with AMR)
	protected int mBufferSize = 16384;
	protected int mAudioSource = 1998;

	/** Session retaining captured PCM and forwarding it to the active recorder. */
	protected volatile PcmRecorderSession mPcmSession;
	protected RdsSnapshot mRdsSnapshot = RdsSnapshot.EMPTY;

	/** Duration (seconds) of recent PCM history retained during playback (0 = disabled). */
	protected int mPreRollSeconds;

	/** Preference value deferred until the active recording is stopped. */
	private Integer mPendingPreRollSeconds;

	/** Brief silent track that registers the app as the active media-button player on Android 12+. */
	private AudioTrack mPlaybackActivityTrack;
	private Handler mPlaybackKeeperHandler;
	private final Runnable mStopPlaybackKeeper = this::stopPlaybackActivityKeeper;

	public AudioService(final Context context) {
		this(
				(AudioManager) context.getSystemService(Context.AUDIO_SERVICE),
				Storage.get(context).getRecordingPreRollSeconds()
		);
	}

	public AudioService(final AudioManager audioManager, final int preRollSeconds) {
		mAudioManager = audioManager;
		mPreRollSeconds = Math.max(0, preRollSeconds);
		mPcmSession = createPcmSession(mPreRollSeconds);
	}

	/**
	 * Start recording audio from a specific source and write to normal audio output
	 */
	public abstract void startAudio();

	/**
	 * Stop redirecting audio
	 */
	public abstract void stopAudio();

	/**
	 * @return PCM format produced by this audio service's capture source.
	 */
	public abstract PcmFormat getPcmFormat();

	protected final boolean isPreRollEnabled() {
		return mPreRollSeconds > 0;
	}

	protected final PcmRecorderSession createPcmSession(final int preRollSeconds) {
		final PcmFormat pcmFormat = getPcmFormat();
		return new PcmRecorderSession(
				pcmFormat.sampleRateHz(),
				pcmFormat.channelCount(),
				Math.max(0, preRollSeconds)
		);
	}

	@Override
	public synchronized void updateRds(final RdsSnapshot snapshot) {
		mRdsSnapshot = snapshot;
		mPcmSession.updateRds(snapshot);
	}

	/**
	 * Applies the recording pre-roll duration or defers it during active recording.
	 *
	 * @param preRollSeconds Duration in seconds (0 disables pre-roll)
	 */
	public synchronized void setPreRollSeconds(final int preRollSeconds) {
		final int clamped = Math.max(0, preRollSeconds);

		if (mPcmSession.isRecording()) {
			mPendingPreRollSeconds = clamped;
			return;
		}

		applyPreRollSeconds(clamped);
	}

	/** Applies any pre-roll preference change that was deferred while recording. */
	protected synchronized void applyPendingPreRollSeconds() {
		if (mPendingPreRollSeconds != null) {
			applyPreRollSeconds(mPendingPreRollSeconds);
			mPendingPreRollSeconds = null;
		}
	}

	/** Applies the preference by replacing the inactive PCM history buffer. */
	protected void applyPreRollSeconds(final int preRollSeconds) {
		mPreRollSeconds = Math.max(0, preRollSeconds);
		mPcmSession = createPcmSession(mPreRollSeconds);
		mPcmSession.updateRds(mRdsSnapshot);
	}

	/**
	 * @return Current FM audio output route.
	 */
	public AudioOutput getOutput() {
		return AudioOutput.HEADPHONES;
	}

	/**
	 * Update FM output route when user switches output device.
	 */
	public void setOutput(final AudioOutput output) {
		// Default implementation does nothing.
	}

	/**
	 * AudioSource:
	 * DEFAULT              work, HQ, loud
	 * MIC                  work, HW
	 * VOICE_UPLINK         not work
	 * VOICE_DOWNLINK       not work
	 * VOICE_CALL           not work
	 * CAMCORDER            work, LQ, very sensitive
	 * VOICE_RECOGNITION    work, LQ, only left channel
	 * VOICE_COMMUNICATION  work, LQ, very sensitive
	 * REMOTE_SUBMIX        not work
	 * 1998 = FM            work (Mi A1) / not work (Xperia L)
	 */
	protected AudioRecord getAudioRecorder() {
		// AUDIO_CHANNEL_IN_FRONT_BACK?
		try {
			final AudioRecord recorder = new AudioRecord(
					mAudioSource,
					mSampleRate,
					AudioFormat.CHANNEL_IN_STEREO,
					AudioFormat.ENCODING_PCM_16BIT,
					mBufferSize
			);

			sleep(200);

			if (recorder.getState() == AudioRecord.STATE_INITIALIZED) { // If works, then done
				return recorder;
			}
		} catch (Exception e) {
			e.printStackTrace();
		}

		return null;
	}

	protected void requestForFocus(boolean needFocus) {
		if (needFocus) { // If focus desired...
			mAudioManager.requestAudioFocus(null, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK);
		} else { // If focus return...
			mAudioManager.abandonAudioFocus(null);
		}
	}

	/**
	 * Plays a brief (200 ms) silent AudioTrack on Android 12+ so AudioService registers an
	 * active playback event and assigns our MediaSession as the media button session, then
	 * immediately releases the track so AudioFlinger can return to standby and allow deep sleep.
	 */
	public void pulsePlaybackActivity() {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
			return;
		}

		stopPlaybackActivityKeeper();

		final int sampleRate = 44100;
		final int durationMs = 200;
		final int frames = (sampleRate * durationMs) / 1000;
		final int byteCount = frames * 2; // 16-bit mono

		AudioTrack track = null;
		try {
			track = new AudioTrack.Builder()
					.setAudioAttributes(new AudioAttributes.Builder()
							.setUsage(AudioAttributes.USAGE_MEDIA)
							.setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
							.build())
					.setAudioFormat(new AudioFormat.Builder()
							.setEncoding(AudioFormat.ENCODING_PCM_16BIT)
							.setSampleRate(sampleRate)
							.setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
							.build())
					.setTransferMode(AudioTrack.MODE_STATIC)
					.setBufferSizeInBytes(byteCount)
					.build();

			track.write(new byte[byteCount], 0, byteCount);
			track.setVolume(0f);
			track.play();
			mPlaybackActivityTrack = track;
			if (mPlaybackKeeperHandler == null) {
				mPlaybackKeeperHandler = new Handler(Looper.getMainLooper());
			}
			mPlaybackKeeperHandler.postDelayed(mStopPlaybackKeeper, durationMs + 50L);
		} catch (final Throwable t) {
			Log.w("rfm/audio", "Silent pulse failed; headset media keys may not route", t);
			if (track != null) {
				track.release();
			}
		}
	}

	/** Stops and releases the silent playback activity track, if running. */
	protected void stopPlaybackActivityKeeper() {
		if (mPlaybackKeeperHandler != null) {
			mPlaybackKeeperHandler.removeCallbacks(mStopPlaybackKeeper);
		}
		if (mPlaybackActivityTrack == null) {
			return;
		}

		try {
			mPlaybackActivityTrack.stop();
		} catch (final IllegalStateException ignored) {
		}
		mPlaybackActivityTrack.release();
		mPlaybackActivityTrack = null;
	}
}
