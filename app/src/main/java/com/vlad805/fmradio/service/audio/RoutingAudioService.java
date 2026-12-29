package com.vlad805.fmradio.service.audio;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.pm.PackageManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.AudioFormat;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioRecordingConfiguration;
import android.os.Handler;
import android.os.Looper;
import android.os.Build;
import android.os.Environment;
import android.os.SystemClock;
import android.util.Log;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.annotation.RequiresApi;
import androidx.annotation.RequiresPermission;
import androidx.core.content.ContextCompat;
import androidx.media.VolumeProviderCompat;

import com.vlad805.fmradio.service.fm.RecordError;
import com.vlad805.fmradio.service.recording.IFMRecorder;
import com.vlad805.fmradio.service.recording.PcmFormat;
import com.vlad805.fmradio.service.recording.RecordingStorage;

import java.io.IOException;

/**
 * FM2/Helium devices route FM audio directly inside audio HAL.
 * No AudioRecord bridge is needed here.
 */
public class RoutingAudioService extends AudioService {
	// Values from @hide Android API
	private static final String ACTION_VOLUME_CHANGED = "android.media.VOLUME_CHANGED_ACTION";
	private static final String EXTRA_VOLUME_STREAM_TYPE = "android.media.EXTRA_VOLUME_STREAM_TYPE";
	private static final int FM_ROUTE_SETTLE_TIMEOUT_MS = 300;
	private static final int FM_ROUTE_POLL_INTERVAL_MS = 25;

	public interface RemoteVolumeHost {
		void setRemoteVolumeProvider(VolumeProviderCompat provider);
	}

	private final Context mContext;
	private final RoutedAudioPolicy mPolicy;
	private boolean mIsActive = false;
	private final PreRollRetryState mPreRollRetry = new PreRollRetryState();
	private boolean mVolumeListenerRegistered = false;
	private volatile RemoteVolumeHost mRemoteVolumeHost;
	private volatile BluetoothPcmBridge mBluetoothBridge;

	/** Guards capture lifecycle without colliding with AudioService monitor. */
	private final Object mCaptureLock = new Object();

	/** FM input capture kept alive while pre-roll or on-demand recording is active. */
	private volatile AudioRecord mRecordingAudioRecord;
	private final Handler mMain = new Handler(Looper.getMainLooper());
	private final CaptureForeground mForeground;
	private Runnable mRemoveMonitor;

	public interface CaptureForeground {
		void setActive(boolean active) throws RecordError;
	}

	/** Worker continuously reading PCM from {@link #mRecordingAudioRecord}. */
	private Thread mRecordingThread;

	/** Destination recorder used by the current recording request. */
	private volatile IFMRecorder mPcmRecorder;

	private final BroadcastReceiver mVolumeReceiver = new BroadcastReceiver() {
		@Override
		public void onReceive(final Context context, final Intent intent) {
			if (intent == null || !ACTION_VOLUME_CHANGED.equals(intent.getAction()) || !mIsActive) {
				return;
			}

			final int streamType = intent.getIntExtra(EXTRA_VOLUME_STREAM_TYPE, -1);
			if (streamType != AudioManager.STREAM_MUSIC) {
				return;
			}

			mPolicy.onMusicVolumeChanged(getOutput());
		}
	};

	public RoutingAudioService(final Context context, final RoutedAudioPolicy policy,
			final CaptureForeground foreground) {
		super(context);
		mContext = context.getApplicationContext();
		mPolicy = policy;
		mForeground = foreground;
	}

	public void setRemoteVolumeHost(final RemoteVolumeHost host) {
		mRemoteVolumeHost = host;
	}

	@Override
	protected boolean isAudioActive() {
		return mIsActive;
	}

	@Override
	public void startAudio() {
		if (mIsActive) {
			Log.d(TAG, "startAudio: already active, refreshing route");
			mPolicy.applyRoute(true, getOutput(), true);
			return;
		}

		final AudioOutput initialOutput = resolvePlaybackStartOutput();
		Log.d(TAG, "startAudio: enabling FM route output=" + initialOutput);
		requestForFocus(true);
		registerVolumeListener();
		registerAudioDeviceCallback();
		mIsActive = true;
		mPolicy.applyRoute(true, initialOutput, true);
		// Sync V4L2 FOR_MEDIA on speaker-only startup without triggering HCI_QCOM's
		// Slimbus restart (afterOutputChanged is only for mid-session route switches).
		mPolicy.onInitialRouteApplied(initialOutput);
		notifyOutputChanged(initialOutput);
		mPreRollRetry.onAutoStart(
				isPreRollEnabled(),
				hasRecordAudioPermission(),
				this::startPcmCapture,
				this::showPreRollToast,
				() -> Log.i(TAG, "Deferring pre-roll capture until RFM Radio becomes visible")
		);
	}

	/**
	 * Attempts to start pre-roll capture that was deferred while playback started
	 * without a visible activity on Android 11+ or before microphone permission was granted.
	 */
	public void retryDeferredPreRoll() {
		mPreRollRetry.onRetryVisible(
				mIsActive,
				isPreRollEnabled(),
				mRecordingAudioRecord != null,
				hasRecordAudioPermission(),
				this::startPcmCapture,
				this::showPreRollToast,
				() -> Log.i(TAG, "Deferring pre-roll capture until RFM Radio becomes visible")
		);
	}

	private void showPreRollToast(final String message, final Throwable error) {
		Log.w(TAG, "Cannot start pre-roll capture", error);
		Toast.makeText(mContext, message, Toast.LENGTH_LONG).show();
	}

	interface PreRollCaptureStarter {
		void start() throws RecordError;
	}

	interface PreRollErrorReporter {
		void report(String message, Throwable error);
	}

	static final class PreRollRetryState {
		boolean deferred;

		void onAutoStart(
				final boolean preRollEnabled,
				final boolean hasPermission,
				final PreRollCaptureStarter starter,
				final PreRollErrorReporter errorReporter,
				final Runnable onDeferred
		) {
			if (!preRollEnabled) {
				deferred = false;
				return;
			}

			if (!hasPermission) {
				deferred = true;
				return;
			}

			attemptStart(false, starter, errorReporter, onDeferred);
		}

		void onManualEnable(
				final boolean audioActive,
				final boolean preRollEnabled,
				final boolean hasPermission,
				final PreRollCaptureStarter starter,
				final PreRollErrorReporter errorReporter,
				final Runnable onDeferred
		) {
			if (!preRollEnabled) {
				deferred = false;
				return;
			}

			if (!audioActive) {
				deferred = false;
				return;
			}

			if (!hasPermission) {
				deferred = true;
				return;
			}

			attemptStart(true, starter, errorReporter, onDeferred);
		}

		void onRetryVisible(
				final boolean audioActive,
				final boolean preRollEnabled,
				final boolean captureRunning,
				final boolean hasPermission,
				final PreRollCaptureStarter starter,
				final PreRollErrorReporter errorReporter,
				final Runnable onDeferred
		) {
			if (!audioActive || !preRollEnabled || captureRunning) {
				deferred = false;
				return;
			}

			if (!deferred || !hasPermission) {
				return;
			}

			// Clear before attempting so a genuine hardware/HAL error cannot spin on every foreground transition.
			deferred = false;
			attemptStart(false, starter, errorReporter, onDeferred);
		}

		void clear() {
			deferred = false;
		}

		private void attemptStart(
				final boolean showDeferredToast,
				final PreRollCaptureStarter starter,
				final PreRollErrorReporter errorReporter,
				final Runnable onDeferred
		) {
			try {
				starter.start();
				deferred = false;
			} catch (final RecordError error) {
				if (error.isCaptureDeferred()) {
					deferred = true;
					onDeferred.run();

					if (showDeferredToast) {
						errorReporter.report(error.getMessage(), error);
					}
				} else {
					deferred = false;
					errorReporter.report(error.getMessage(), error);
				}
			}
		}
	}

	@Override
	public void stopAudio() {
		mPreRollRetry.clear();

		if (!mIsActive) {
			Log.d(TAG, "stopAudio: already inactive");
			return;
		}

		stopRecord();
		stopBluetoothBridge();
		stopPcmCapture();
		mPcmSession.clearHistory();

		final AudioOutput activeOutput = getOutput();

		// Tear down the currently active HAL route before resetting transient BLUETOOTH state,
		// so the next startAudio() resolves fresh hardware defaults instead of a stale BT route.
		Log.d(TAG, "stopAudio: disabling FM route output=" + activeOutput);
		mPolicy.applyRoute(false, activeOutput, false);

		mIsActive = false;
		mRouteController.onPlaybackStop();
		stopPlaybackActivityKeeper();
		unregisterAudioDeviceCallback();
		unregisterVolumeListener();
		requestForFocus(false);
	}

	@Override
	public PcmFormat getPcmFormat() {
		return PcmFormat.PCM16_STEREO_48000;
	}

	@Override
	protected boolean applyAudioOutput(
			@NonNull final AudioOutput target,
			@Nullable final AudioOutput previous
	) {
		Log.d(TAG, "applyAudioOutput: " + previous + " -> " + target + " active=" + mIsActive);

		if (target == AudioOutput.BLUETOOTH) {
			return enableBluetoothOutput();
		}

		final boolean wasBluetooth = previous == AudioOutput.BLUETOOTH || mBluetoothBridge != null;

		if (wasBluetooth) {
			stopBluetoothBridge();

			if (!hasCaptureConsumers()) {
				stopPcmCapture();
			}
		}

		if (mIsActive) {
			// Always refresh volume gain on route changes because speaker and wired
			// headphones use different STREAM_MUSIC dB curves in Android's AudioService.
			mPolicy.applyRoute(true, target, true);
		}

		mPolicy.afterOutputChanged(target);

		return true;
	}

	private boolean enableBluetoothOutput() {
		if (!mIsActive) {
			return false;
		}

		final AudioDeviceInfo btDevice = AudioOutputDevices.findBluetoothOutputDevice(mAudioManager);

		if (btDevice == null) {
			Log.w(TAG, "enableBluetoothOutput: no Bluetooth audio output device connected");
			return false;
		}

		if (!hasRecordAudioPermission()) {
			Log.w(TAG, "enableBluetoothOutput: RECORD_AUDIO permission missing");
			return false;
		}

		final BluetoothPcmBridge bridge = BluetoothPcmBridge.open(getPcmFormat(), btDevice);

		if (bridge == null) {
			return false;
		}

		stopBluetoothBridge();
		mBluetoothBridge = bridge;
		mPolicy.applyRoute(true, AudioOutput.BLUETOOTH, false);

		try {
			startPcmCapture();
		} catch (final RecordError error) {
			Log.e(TAG, "enableBluetoothOutput: FM PCM capture failed", error);
			stopBluetoothBridge();
			return false;
		}

		return true;
	}

	private void stopBluetoothBridge() {
		final BluetoothPcmBridge bridge = mBluetoothBridge;
		mBluetoothBridge = null;

		if (bridge != null) {
			bridge.close();
		}
	}

	private void registerVolumeListener() {
		if (mVolumeListenerRegistered) {
			return;
		}
		ContextCompat.registerReceiver(
				mContext,
				mVolumeReceiver,
				new IntentFilter(ACTION_VOLUME_CHANGED),
				ContextCompat.RECEIVER_EXPORTED
		);
		mVolumeListenerRegistered = true;
	}

	private void unregisterVolumeListener() {
		if (!mVolumeListenerRegistered) {
			return;
		}
		try {
			mContext.unregisterReceiver(mVolumeReceiver);
		} catch (Throwable t) {
			Log.w(TAG, "unregisterVolumeListener failed", t);
		}
		mVolumeListenerRegistered = false;
	}

	@RequiresPermission(Manifest.permission.RECORD_AUDIO)
    @Override
	public void startRecord(final IFMRecorder recorder) throws RecordError {
		if (mPcmRecorder != null) {
			Log.d(TAG, "startRecord: already recording");
			return;
		}

		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q
				&& !Environment.MEDIA_MOUNTED.equals(Environment.getExternalStorageState())
		) {
			throw new RecordError("External storage is not mounted");
		}

		ensureRecordingPermissions();

		startPcmCapture();

		try {
			mPcmSession.start(recorder);
		} catch (RecordError | RuntimeException error) {
			if (!hasCaptureConsumers()) {
				stopPcmCapture();
			}
			throw error;
		}

		mPcmRecorder = recorder;
		mPreRollRetry.clear();
	}

	/**
	 * Starts continuous PCM capture from Android's FM tuner input device.
	 *
	 * @throws RecordError If the FM input cannot be opened
	 */
	@SuppressLint("MissingPermission")
	private void startPcmCapture() throws RecordError {
		synchronized (mCaptureLock) {
			if (mRecordingAudioRecord != null) {
				if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isSilenced(mRecordingAudioRecord)) {
					captureFailed(mRecordingAudioRecord, new IOException("Android silenced FM input"));
					throw new RecordError("Android silenced FM input");
				}

				return;
			}

			if (!hasRecordAudioPermission()) {
				throw new RecordError("Please allow microphone access before recording");
			}

			mForeground.setActive(true);
			boolean started = false;

			try {
				startPcmCaptureLocked();
				started = true;
			} catch (RuntimeException error) {
				Log.e(TAG, "FM capture initialization failed", error);
				throw new RecordError("Cannot initialize FM capture");
			} finally {
				if (!started) {
					if (mRecordingAudioRecord != null) {
						stopPcmCapture();
					} else {
						mForeground.setActive(false);
					}
				}
			}
		}
	}

	@SuppressLint("MissingPermission")
	private void startPcmCaptureLocked() throws RecordError {
		final AudioDeviceInfo fmTuner = findFmTunerInputDevice();
		if (fmTuner == null) {
			throw new RecordError("FM Tuner input device not found");
		}

		final PcmFormat pcmFormat = getPcmFormat();
		final int bufferSize = AudioRecord.getMinBufferSize(
				pcmFormat.sampleRateHz(),
				AudioFormat.CHANNEL_IN_STEREO,
				AudioFormat.ENCODING_PCM_16BIT
		);
		if (bufferSize <= 0) {
			throw new RecordError("AudioRecord buffer init failed");
		}

		final AudioFormat format = new AudioFormat.Builder()
				.setSampleRate(pcmFormat.sampleRateHz())
				.setEncoding(AudioFormat.ENCODING_PCM_16BIT)
				.setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
				.build();

		mPolicy.beforeCaptureStart();

		final AudioRecord audioRecord;

		try {
			audioRecord = createFmAudioRecord(format, bufferSize * 2, fmTuner, pcmFormat);
		} catch (RuntimeException error) {
			mPolicy.onCaptureStartFailed();
			throw error;
		}

		if (audioRecord == null) {
			mPolicy.onCaptureStartFailed();
			throw new RecordError("AudioRecord init failed");
		}

		mRecordingAudioRecord = audioRecord;
		mPolicy.onCaptureStarted(mRemoteVolumeHost);

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
			monitorCapture(audioRecord);
		}

		// AudioRecord is created with bufferSize * 2 bytes; each PCM_16BIT sample is 2 bytes,
		// so its internal ringbuffer holds bufferSize * 2 / 2 = bufferSize shorts.
		final int recordBufferShorts = (bufferSize * 2) / 2;
		final RoutedAudioPolicy.CapturePcmProcessor pcmProcessor = mPolicy.createCapturePcmProcessor(recordBufferShorts);

		mRecordingThread = new Thread(() -> {
			final short[] buffer = new short[bufferSize / 2];
			// Set only on unexpected FM input loss (route change or dead audio server).
			// Normal user-initiated teardown via stopPcmCapture() clears mRecordingAudioRecord
			// and interrupts this thread first, so it never reports a capture failure.
			Throwable captureFailure = null;
			try {
				while (mRecordingAudioRecord == audioRecord && !Thread.currentThread().isInterrupted()) {
					final int read = audioRecord.read(buffer, 0, buffer.length);

					if (mRecordingAudioRecord != audioRecord) {
						break;
					}

					if (read > 0) {
						if (!isActiveFmCapture(audioRecord)) {
							Log.e(TAG, "FM capture lost FM_TUNER route, stopping capture");
							if (mRecordingAudioRecord == audioRecord && !Thread.currentThread().isInterrupted()) {
								captureFailure = new IOException("FM capture lost FM_TUNER route");
							}
							break;
						}
						if (pcmProcessor != null) {
							pcmProcessor.process(buffer, read);
						}
						mPcmSession.append(buffer, read);

						final BluetoothPcmBridge btBridge = mBluetoothBridge;

						if (btBridge != null) {
							btBridge.write(buffer, read);
						}
					} else if (read == AudioRecord.ERROR_DEAD_OBJECT) {
						Log.e(TAG, "FM capture audio server died");
						captureFailure = new IOException("FM capture audio server died");
						break;
					} else {
						Log.w(TAG, "FM capture read returned " + read);
						SystemClock.sleep(read < 0 ? 100 : 10);
					}
				}
			} catch (RuntimeException error) {
				captureFailure = error;
			} finally {
				if (captureFailure != null) {
					final Throwable failure = captureFailure;
					mMain.post(() -> captureFailed(audioRecord, failure));
				}
			}
		}, "Fm2RecordPcm");
		mRecordingThread.start();
	}

	@RequiresApi(29)
	private void monitorCapture(AudioRecord record) throws RecordError {
		final int session = record.getAudioSessionId();
		final AudioManager.AudioRecordingCallback callback = new AudioManager.AudioRecordingCallback() {
			@Override
			public void onRecordingConfigChanged(java.util.List<AudioRecordingConfiguration> configs) {
				for (AudioRecordingConfiguration config : configs) {
					if (silenced(session, config.getClientAudioSessionId(), config.isClientSilenced())) {
						captureFailed(record, new IOException("Android silenced FM input"));
						return;
					}
				}
			}
		};

		record.registerAudioRecordingCallback(mMain::post, callback);
		mRemoveMonitor = () -> record.unregisterAudioRecordingCallback(callback);

		if (isSilenced(record)) {
			mPcmSession.clearHistory();
			throw new RecordError("Android silenced FM input");
		}
	}

	@RequiresApi(29)
	private static boolean isSilenced(AudioRecord record) {
		try {
			final AudioRecordingConfiguration current = record.getActiveRecordingConfiguration();

			return current != null && silenced(
					record.getAudioSessionId(),
					current.getClientAudioSessionId(),
					current.isClientSilenced()
			);
		} catch (RuntimeException error) {
			Log.w(TAG, "Cannot query capture state", error);
			return false;
		}
	}

	static boolean silenced(int expected, int actual, boolean muted) {
		return expected == actual && muted;
	}

	// Serialized with record start/stop and route changes on the main thread.
	private void captureFailed(AudioRecord record, Throwable error) {
		if (mRecordingAudioRecord != record) {
			return;
		}

		final boolean recording = mPcmRecorder != null;
		mPreRollRetry.clear();
		mPcmRecorder = null;
		mPcmSession.failAsync(error);
		stopPcmCapture();
		mPcmSession.clearHistory();

		if (!recording) {
			Toast.makeText(mContext, error.getMessage(), Toast.LENGTH_LONG).show();
		}

		if (mBluetoothBridge != null) {
			stopBluetoothBridge();
			handleBluetoothCaptureLost();
		}

		applyPendingPreRollSeconds();
	}

	@Override
	public void stopRecord() {
		if (mPcmRecorder == null) {
			return;
		}

		if (
				Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
				mRecordingAudioRecord != null &&
				isSilenced(mRecordingAudioRecord)
		) {
			captureFailed(mRecordingAudioRecord, new IOException("Android silenced FM input"));
			return;
		}

		Log.d(TAG, "stopRecord");
		mPcmSession.stopAsync();
		mPcmRecorder = null;

		if (!hasCaptureConsumers()) {
			stopPcmCapture();
		}

		applyPendingPreRollSeconds();
	}

	/** Reconfigures PCM history and starts or stops persistent HAL capture. */
	@Override
	protected void applyPreRollSeconds(final int preRollSeconds) {
		final boolean enabled = preRollSeconds > 0;

		if (!hasCaptureConsumers(enabled, mPcmRecorder != null, mBluetoothBridge != null)) {
			mPreRollRetry.clear();
			stopPcmCapture();
		}

		super.applyPreRollSeconds(preRollSeconds);

		mPreRollRetry.onManualEnable(
				mIsActive,
				enabled,
				hasRecordAudioPermission(),
				this::startPcmCapture,
				this::showPreRollToast,
				() -> Log.i(TAG, "Deferring pre-roll capture until RFM Radio becomes visible")
		);
	}

	private boolean hasCaptureConsumers() {
		return hasCaptureConsumers(isPreRollEnabled(), mPcmRecorder != null, mBluetoothBridge != null);
	}

	static boolean hasCaptureConsumers(
			final boolean preRollEnabled,
			final boolean recordingActive,
			final boolean bluetoothActive
	) {
		return preRollEnabled || recordingActive || bluetoothActive;
	}

	/** Stops the HAL capture worker and releases its {@link AudioRecord}. */
	private void stopPcmCapture() {
		final AudioRecord audioRecord;
		final Thread recordingThread;

		// Detach the capture first so the read loop cannot publish more PCM.
		synchronized (mCaptureLock) {
			audioRecord = mRecordingAudioRecord;
			recordingThread = mRecordingThread;
			mRecordingAudioRecord = null;
			mRecordingThread = null;
		}

		if (audioRecord == null) {
			return;
		}

		if (mRemoveMonitor != null) {
			try {
				mRemoveMonitor.run();
			} catch (RuntimeException error) {
				Log.w(TAG, "Cannot detach capture monitor", error);
			}

			mRemoveMonitor = null;
		}

		if (recordingThread != null) {
			recordingThread.interrupt();
		}
		// AudioRecord.stop() unblocks a pending read on supported HALs.
		try {
			audioRecord.stop();
		} catch (Throwable error) {
			Log.w(TAG, "AudioRecord.stop failed", error);
		}

		// The AudioRecord must not be released while its worker can still use it.
		if (recordingThread != null && recordingThread != Thread.currentThread()) {
			boolean interrupted = false;
			while (recordingThread.isAlive()) {
				try {
					recordingThread.join();
				} catch (InterruptedException error) {
					interrupted = true;
				}
			}
			if (interrupted) {
				Thread.currentThread().interrupt();
			}
		}

		try {
			audioRecord.release();
			mPolicy.onCaptureStopped(mRemoteVolumeHost);
		} finally {
			try {
				mForeground.setActive(false);
			} catch (RecordError error) {
				Log.w(TAG, "Cannot drop capture foreground type", error);
			}
		}
	}

	interface CaptureCandidate {
		boolean isInitialized();

		boolean matchesFormat(PcmFormat format);

		boolean setPreferredFmDevice();

		void startRecording();

		int getRecordingState();

		Integer getRoutedDeviceType();

		void stop();

		void release();
	}

	interface CaptureCandidateFactory {
		CaptureCandidate create(int source);
	}

	static boolean isActiveFmCapture(final AudioRecord audioRecord) {
		if (audioRecord.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) {
			return false;
		}
		final AudioDeviceInfo routed = audioRecord.getRoutedDevice();
		return routed == null || routed.getType() == AudioDeviceInfo.TYPE_FM_TUNER;
	}

	static boolean isVerifiedFmRoute(final int recordingState, final Integer routedDeviceType) {
		return recordingState == AudioRecord.RECORDSTATE_RECORDING
				&& routedDeviceType != null
				&& routedDeviceType == AudioDeviceInfo.TYPE_FM_TUNER;
	}

	static CaptureCandidate selectVerifiedFmCapture(
			final int[] sources,
			final PcmFormat pcmFormat,
			final CaptureCandidateFactory factory,
			final long settleTimeoutMs,
			final long pollIntervalMs
	) {
		for (final int source : sources) {
			CaptureCandidate candidate = null;
			try {
				candidate = factory.create(source);
				if (candidate == null || !candidate.isInitialized() || !candidate.matchesFormat(pcmFormat)) {
					if (candidate != null) {
						candidate.release();
					}
					continue;
				}
				if (!candidate.setPreferredFmDevice()) {
					Log.w(TAG, "createFmAudioRecord: setPreferredDevice(FM Tuner) rejected for source=" + source);
					candidate.release();
					continue;
				}
				candidate.startRecording();
				if (waitForVerifiedFmRoute(candidate, settleTimeoutMs, pollIntervalMs)) {
					return candidate;
				}
				Log.w(TAG, "createFmAudioRecord: routed device is not FM_TUNER for source=" + source);
				try {
					candidate.stop();
				} catch (Throwable ignored) {
				}
				candidate.release();
			} catch (Throwable t) {
				Log.w(TAG, "createFmAudioRecord: source=" + source + " failed", t);
				if (candidate != null) {
					candidate.release();
				}
			}
		}
		return null;
	}

	private static boolean waitForVerifiedFmRoute(
			final CaptureCandidate candidate,
			final long settleTimeoutMs,
			final long pollIntervalMs
	) {
		final long deadlineMs = System.currentTimeMillis() + Math.max(0L, settleTimeoutMs);
		while (true) {
			if (candidate.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) {
				return false;
			}
			final Integer routedType = candidate.getRoutedDeviceType();
			if (routedType != null) {
				return routedType == AudioDeviceInfo.TYPE_FM_TUNER;
			}
			final long remainingMs = deadlineMs - System.currentTimeMillis();
			if (remainingMs <= 0L) {
				return false;
			}
			try {
				Thread.sleep(Math.min(pollIntervalMs, remainingMs));
			} catch (InterruptedException e) {
				Thread.currentThread().interrupt();
				return false;
			}
		}
	}

	@SuppressLint("MissingPermission")
	private AudioRecord createFmAudioRecord(
			final AudioFormat format,
			final int bufferBytes,
			final AudioDeviceInfo fmTuner,
			final PcmFormat pcmFormat
	) {
		final int[] sources = mPolicy.getCaptureAudioSources();
		final AudioRecord[] selected = new AudioRecord[1];
		final CaptureCandidate winner = selectVerifiedFmCapture(
				sources,
				pcmFormat,
				source -> {
					final AudioRecord record = new AudioRecord.Builder()
							.setAudioSource(source)
							.setAudioFormat(format)
							.setBufferSizeInBytes(bufferBytes)
							.build();
					return new CaptureCandidate() {
						@Override
						public boolean isInitialized() {
							return record.getState() == AudioRecord.STATE_INITIALIZED;
						}

						@Override
						public boolean matchesFormat(final PcmFormat expected) {
							return expected.matches(record.getSampleRate(), record.getChannelCount());
						}

						@Override
						public boolean setPreferredFmDevice() {
							return record.setPreferredDevice(fmTuner);
						}

						@Override
						public void startRecording() {
							record.startRecording();
							selected[0] = record;
						}

						@Override
						public int getRecordingState() {
							return record.getRecordingState();
						}

						@Override
						public Integer getRoutedDeviceType() {
							final AudioDeviceInfo routed = record.getRoutedDevice();
							return routed != null ? routed.getType() : null;
						}

						@Override
						public void stop() {
							record.stop();
						}

						@Override
						public void release() {
							if (selected[0] == record) {
								selected[0] = null;
							}
							record.release();
						}
					};
				},
				FM_ROUTE_SETTLE_TIMEOUT_MS,
				FM_ROUTE_POLL_INTERVAL_MS
		);
		return winner != null ? selected[0] : null;
	}

	private void ensureRecordingPermissions() throws RecordError {
		if (!hasRecordAudioPermission()) {
			throw new RecordError("Please allow microphone access before recording");
		}

		if (
				RecordingStorage.requiresStoragePermission(mContext)
				&&
				mContext.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED
		) {
			throw new RecordError("Please allow storage access before recording");
		}
	}

	/** @return Whether microphone access needed for FM input capture is granted. */
	private boolean hasRecordAudioPermission() {
		return mContext.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
	}

	private AudioDeviceInfo findFmTunerInputDevice() {
		if (mAudioManager == null) {
			return null;
		}
		for (final AudioDeviceInfo device : mAudioManager.getDevices(AudioManager.GET_DEVICES_INPUTS)) {
			Log.d(TAG, "input device: type=" + device.getType() + " product=" + device.getProductName());
			if (device.getType() == AudioDeviceInfo.TYPE_FM_TUNER) {
				Log.d(TAG, "findFmTunerInputDevice: found " + device.getProductName());
				return device;
			}
		}
		return null;
	}
}
