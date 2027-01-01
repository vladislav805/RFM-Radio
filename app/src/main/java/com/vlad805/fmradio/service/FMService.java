package com.vlad805.fmradio.service;

import android.app.Notification;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.media.AudioManager;
import android.os.Binder;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.support.v4.media.MediaMetadataCompat;
import android.support.v4.media.session.MediaSessionCompat;
import android.support.v4.media.session.PlaybackStateCompat;
import android.util.Log;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.app.ServiceCompat;
import androidx.core.content.ContextCompat;
import androidx.media.VolumeProviderCompat;

import com.vlad805.fmradio.BuildConfig;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.controller.EventListener;
import com.vlad805.fmradio.controller.FavoriteController;
import com.vlad805.fmradio.controller.RadioServiceController;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.StateListener;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.diagnostics.DiagnosticLogCollector;
import com.vlad805.fmradio.recordings.RecordingAudioPlayer;
import com.vlad805.fmradio.enums.ButtonAction;
import com.vlad805.fmradio.enums.Direction;
import com.vlad805.fmradio.enums.RecordingFormat;
import com.vlad805.fmradio.RFMApplication;
import com.vlad805.fmradio.service.fm.RecordError;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.RadioPermissionHelper;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.models.FavoriteStation;
import com.vlad805.fmradio.service.audio.AudioLifecycle;
import com.vlad805.fmradio.service.audio.AudioOutput;
import com.vlad805.fmradio.service.audio.AudioSelection;
import com.vlad805.fmradio.service.audio.AudioService;
import com.vlad805.fmradio.service.audio.LightAudioService;
import com.vlad805.fmradio.service.audio.QualcommRoutedAudio;
import com.vlad805.fmradio.service.audio.RoutingAudioService;
import com.vlad805.fmradio.service.audio.SamsungS610Audio;
import com.vlad805.fmradio.service.fm.FMEventCallback;
import com.vlad805.fmradio.service.fm.RadioStatePatch;
import com.vlad805.fmradio.service.fm.implementation.NativeTunerController;
import com.vlad805.fmradio.service.recording.IAudioRecordable;
import com.vlad805.fmradio.service.recording.RdsSnapshot;
import com.vlad805.fmradio.service.recording.RecordLameService;
import com.vlad805.fmradio.service.recording.RecordOpusService;
import com.vlad805.fmradio.service.recording.RecordRawService;
import com.vlad805.fmradio.service.recording.RecordService;
import com.vlad805.fmradio.service.recording.RecordingListener;
import com.vlad805.fmradio.service.recording.RecordingResult;
import com.vlad805.fmradio.widget.RadioWidgetProvider;

import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.CopyOnWriteArraySet;

public class FMService extends Service implements RadioServiceController, FMEventCallback {
    private static final String TAG = "rfm/service";
    private static final String ACTION_PREFIX = BuildConfig.APPLICATION_ID + ".action.";

    public static final String ACTION_START = ACTION_PREFIX + "START";
    public static final String ACTION_STOP = ACTION_PREFIX + "STOP";
    public static final String ACTION_TOGGLE = ACTION_PREFIX + "TOGGLE";
    public static final String ACTION_RECORD_START = ACTION_PREFIX + "RECORD_START";
    public static final String ACTION_RECORD_STOP = ACTION_PREFIX + "RECORD_STOP";
    public static final String ACTION_NOTIFICATION_SEEK = ACTION_PREFIX + "NOTIFICATION_SEEK";
    public static final String ACTION_WIDGET_SEEK = ACTION_PREFIX + "WIDGET_SEEK";

    public static final String EXTRA_SEEK_DIRECTION = "seek_direction";

    public static final int NOTIFICATION_ID = FMNotificationManager.NOTIFICATION_ID;
    public static final int NOTIFICATION_RECORD_ID = FMNotificationManager.NOTIFICATION_RECORD_ID;

    private static volatile boolean sTunerActive = false;
    private static volatile DiagnosticLogCollector sActiveDiagnosticCollector;

    public static boolean isTunerActive() {
        return sTunerActive;
    }

    @Nullable
    public static DiagnosticLogCollector getActiveDiagnosticCollector() {
        return sActiveDiagnosticCollector;
    }

    public final class LocalBinder extends Binder {
        @NonNull
        public RadioServiceController getController() {
            return FMService.this;
        }
    }

    private final IBinder mBinder = new LocalBinder();
    private final Handler mMainHandler = new Handler(Looper.getMainLooper());
    private final Set<StateListener> mStateListeners = new CopyOnWriteArraySet<>();
    private final Set<EventListener> mEventListeners = new CopyOnWriteArraySet<>();

    private FMNotificationManager mNotifications;
    private MediaSessionCompat mMediaSession;
    private FavoriteController mFavoriteController;

    private NativeTunerController mTunerDriver;
    private TunerDriver mTunerDriverKind;
    private AudioService mAudioService;
    private AudioLifecycle mAudioLifecycle;
    private DiagnosticLogCollector mDiagnosticLogCollector;

    private Storage mStorage;
    private RadioState mState;
    private boolean mSessionActive = false;
    private Scan mScan;
    private int mPendingScanRestoreKhz = 0;
    private long mScanRestoreToken = 0L;
    private boolean mSpectrumActive = false;
    private boolean mCaptureActive;
    private boolean mRecordAction;
    private boolean mDestroyed = false;
    private boolean mLastNotifiedRecording = false;
    private Boolean mLastSessionPlaying;
    private Boolean mLastSessionRecording;
    private String mLastSessionTitle;
    private String mLastSessionSubtitle;
    private boolean mWidgetSeeking = false;
    @Nullable
    private Boolean mAppliedAutoAf;
    private final Runnable mClearWidgetSeeking = () -> {
        if (mWidgetSeeking) {
            mWidgetSeeking = false;
            updateWidget();
        }
    };

    private final SharedPreferences.OnSharedPreferenceChangeListener mPreferenceChangeListener = this::onPreferenceChanged;
    private final RFMApplication.VisibilityListener mAppVisibilityListener = () -> runOnMainThread(this::onAppBecameVisible);

    private final FavoriteController.OnFavoritesChangeListener mFavoritesListener =
            (currentListName, stations) -> runOnMainThread(() -> {
                if (mState != null && mState.getStatus() == TunerStatus.ENABLED) {
                    updateNotification();
                }
            });

    @Nullable
    private RecordingListener mRecordingListener;

    private final class SessionRecordingListener implements RecordingListener {
        @Override
        public void onRecordingStarted(
                final int initialDurationSeconds,
                final int sizeBytes,
                @NonNull final String displayPath
        ) {
            runOnMainThread(() -> {
                if (mDestroyed || mRecordingListener != this || !mSessionActive) {
                    return;
                }

                onInternalStateChanged(mState.applyRecordingStarted(initialDurationSeconds));
                syncEffectiveAutoAf();
            });
        }

        @Override
        public void onRecordingProgress(
                final int durationSeconds,
                final int sizeBytes,
                @NonNull final String displayPath
        ) {
            runOnMainThread(() -> {
                if (
                        mDestroyed ||
                        mRecordingListener != this ||
                        !mState.isRecording()
                ) {
                    return;
                }

                onInternalStateChanged(mState.applyRecordingProgress(durationSeconds));
                mNotifications.showRecordingProgress(durationSeconds, sizeBytes);
            });
        }

        @Override
        public void onRecordingCompleted(@NonNull final RecordingResult result) {
            runOnMainThread(() -> {
                if (mDestroyed || mRecordingListener != this) {
                    return;
                }

                mRecordingListener = null;
                onInternalStateChanged(mState.applyRecordingStopped());
                syncEffectiveAutoAf();
                mNotifications.cancelRecordingProgress();
                mNotifications.showRecordingResult(result, false, mStorage.isRecordingShowNotify());

                for (final EventListener listener : mEventListeners) {
                    listener.onRecordingFinished(result);
                }
            });
        }

        @Override
        public void onRecordingInterrupted(@NonNull final RecordingResult partialResult, @NonNull final Throwable error) {
            Log.e(TAG, "Recording interrupted", error);
            runOnMainThread(() -> {
                if (mDestroyed || mRecordingListener != this) {
                    return;
                }

                mRecordingListener = null;
                onInternalStateChanged(mState.applyRecordingStopped());
                syncEffectiveAutoAf();
                mNotifications.cancelRecordingProgress();
                mNotifications.showRecordingResult(partialResult, true, mStorage.isRecordingShowNotify());

                for (final EventListener listener : mEventListeners) {
                    listener.onRecordingFailed(error.getMessage());
                }
            });
        }

        @Override
        public void onRecordingFailed(@NonNull final Throwable error) {
            Log.e(TAG, "Recording failed", error);
            runOnMainThread(() -> {
                if (mDestroyed || mRecordingListener != this) {
                    return;
                }

                mRecordingListener = null;
                onInternalStateChanged(mState.applyRecordingStopped());
                syncEffectiveAutoAf();
                mNotifications.cancelRecordingProgress();
                Toast.makeText(FMService.this, R.string.record_save_failed, Toast.LENGTH_LONG).show();

                for (final EventListener listener : mEventListeners) {
                    listener.onRecordingFailed(error.getMessage());
                }
            });
        }
    }

    protected void runOnMainThread(@NonNull final Runnable action) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            action.run();
        } else {
            mMainHandler.post(action);
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();

        mStorage = Storage.get(this);
        mState = new RadioState();
        mState.applyFrequency(mStorage.getLastFrequency());
        sTunerActive = false;

        mFavoriteController = FavoriteController.get(this);
        mFavoriteController.addOnChangeListener(mFavoritesListener);
        mNotifications = new FMNotificationManager(this);
        mNotifications.createChannels();
        createMediaSession();

        mStorage.registerOnChangeListener(mPreferenceChangeListener);

        if (getApplication() instanceof RFMApplication) {
            ((RFMApplication) getApplication()).addVisibilityListener(mAppVisibilityListener);
        }

        mTunerDriverKind = TunerDriverDetector.getTunerDriver();
        mTunerDriver = mTunerDriverKind != TunerDriver.NONE
                ? new NativeTunerController(this, mTunerDriverKind)
                : null;

        if (mTunerDriver != null) {
            mTunerDriver.setEventListener(this);
        }
    }

    @Override
    public IBinder onBind(final Intent intent) {
        return mBinder;
    }

    @Override
    public int onStartCommand(final Intent intent, final int flags, final int startId) {
        if (intent == null || intent.getAction() == null) {
            if (!isTunerActive()) {
                stopSelf();
            }
            return START_NOT_STICKY;
        }

        final String action = intent.getAction();
        switch (action) {
            case ACTION_START: {
                // Promotion to Started service triggered by enable().
                break;
            }

            case ACTION_STOP: {
                disable();
                break;
            }

            case ACTION_TOGGLE: {
                if (isTunerActive()) {
                    disable();
                } else {
                    enable();
                }
                break;
            }

            case ACTION_RECORD_START: {
                // Private notification/widget PendingIntent. MediaSession commands
                // and delayed binder calls do not inherit this exemption.
                mRecordAction = true;

                try {
                    startRecord();
                } finally {
                    mRecordAction = false;
                }

                break;
            }

            case ACTION_RECORD_STOP: {
                stopRecord();
                break;
            }

            case ACTION_NOTIFICATION_SEEK: {
                final int direction = intent.getIntExtra(EXTRA_SEEK_DIRECTION, 1);
                performButtonAction(mStorage.getNotificationButtonAction(), direction);
                break;
            }

            case ACTION_WIDGET_SEEK: {
                final int direction = intent.getIntExtra(EXTRA_SEEK_DIRECTION, 1);
                performButtonAction(mStorage.getWidgetButtonAction(), direction);
                break;
            }

            default: {
                Log.w(TAG, "Ignoring unknown service action: " + action);
                break;
            }
        }

        return START_NOT_STICKY;
    }

    // --- RadioServiceController ---

    @NonNull
    @Override
    public RadioState getState() {
        return mState;
    }

    @Override
    public void enable() {
        final TunerStatus status = mState.getStatus();
        if (
                status == TunerStatus.INSTALLING ||
                status == TunerStatus.INSTALLED ||
                status == TunerStatus.LAUNCHING ||
                status == TunerStatus.LAUNCHED ||
                status == TunerStatus.ENABLING ||
                status == TunerStatus.ENABLED
        ) {
            return;
        }

        if (mTunerDriver == null) {
            Log.e(TAG, "Cannot start radio session: no tuner driver available");
            mSessionActive = false;
            onInternalStateChanged(mState.applyStatus(TunerStatus.FATAL_ERROR));
            stopSelf();
            return;
        }

        Log.i(TAG, "Starting radio session: driver=" + mTunerDriverKind);
        RecordingAudioPlayer.pauseActivePlayback();
        mSessionActive = true;
        ContextCompat.startForegroundService(this, new Intent(this, FMService.class).setAction(ACTION_START));
        updateNotification();
        mTunerDriver.prepareBinary();
    }

    @Override
    public void disable() {
        stopPlaybackSession(true);
    }

    @Override
    public void setFrequency(final int kHz) {
        cancelPendingScanRestore();
        applyFrequencyCommand(kHz);
    }

    protected void applyFrequencyCommand(final int kHz) {
        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            mTunerDriver.setFrequency(kHz);
        }
    }

    @Override
    public void jump(@NonNull final Direction direction) {
        cancelPendingScanRestore();

        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            mTunerDriver.jump(direction.getValue());
        }
    }

    @Override
    public void hwSeek(@NonNull final Direction direction) {
        cancelPendingScanRestore();

        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            mWidgetSeeking = true;
            mMainHandler.removeCallbacks(mClearWidgetSeeking);
            mMainHandler.postDelayed(mClearWidgetSeeking, 4000L);
            updateWidget();
            mTunerDriver.hwSeek(direction.getValue());
        }
    }

    @Override
    public void hwSearch() {
        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            final int restoreKhz = mPendingScanRestoreKhz > 0
                    ? mPendingScanRestoreKhz
                    : mState.getFrequency();
            final long startToken = cancelPendingScanRestore();
            mScan = new Scan(restoreKhz > 0 ? restoreKhz : 0, startToken);
            mTunerDriver.hwSearch(mScan);
        }
    }

    @Override
    public void cancelHwSearch() {
        final Scan cancelled = mScan;
        mScan = null;
        final int restoreKhz = cancelled != null && cancelled.restoreFrequencyKhz > 0
                ? cancelled.restoreFrequencyKhz
                : mPendingScanRestoreKhz;

        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            if (restoreKhz > 0) {
                final long token = ++mScanRestoreToken;
                mPendingScanRestoreKhz = restoreKhz;
                mTunerDriver.cancelHwSearch(() -> runOnMainThread(() -> {
                    if (mScanRestoreToken != token || mPendingScanRestoreKhz != restoreKhz) {
                        return;
                    }

                    mPendingScanRestoreKhz = 0;
                    restorePreScanFrequency(restoreKhz);
                }));
            } else {
                mTunerDriver.cancelHwSearch();
            }
        } else {
            cancelPendingScanRestore();
        }
    }

    private long cancelPendingScanRestore() {
        mPendingScanRestoreKhz = 0;
        return ++mScanRestoreToken;
    }

    private void restorePreScanFrequency(final int targetKhz) {
        if (
                targetKhz <= 0 ||
                mDestroyed ||
                mTunerDriver == null ||
                mState == null ||
                mState.getStatus() != TunerStatus.ENABLED
        ) {
            return;
        }

        setFrequency(targetKhz);
    }

    @Override
    public void startSpectrum() {
        cancelPendingScanRestore();

        if (mTunerDriver == null || mState.getStatus() != TunerStatus.ENABLED) {
            return;
        }

        if (mState.isRecording() || mSpectrumActive) {
            for (final EventListener listener : mEventListeners) {
                listener.onSpectrumDone(true);
            }

            return;
        }

        mSpectrumActive = true;
        mTunerDriver.startSpectrum();
    }

    @Override
    public void cancelSpectrum() {
        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            mTunerDriver.cancelSpectrum();
        }
    }

    @Override
    public boolean isSpectrumActive() {
        return mSpectrumActive;
    }

    @Override
    public void setExtendedSignalInfo(final boolean enabled) {
        if (mTunerDriver != null && mState.getStatus() == TunerStatus.ENABLED) {
            mTunerDriver.setExtendedSignalInfo(enabled);
        }
    }

    @Override
    public void setAudioOutput(@NonNull final AudioOutput output) {
        if (mAudioService == null || mState.getStatus() != TunerStatus.ENABLED) {
            return;
        }

        mAudioService.setOutput(output);
        final AudioOutput actual = mAudioService.getOutput();

        if (actual != mState.getAudioOutput()) {
            onInternalStateChanged(mState.applyAudioOutput(actual));
        }
    }

    @Override
    public void startRecord() {
        if (mState.getStatus() != TunerStatus.ENABLED || mRecordingListener != null) {
            return;
        }

        if (mSpectrumActive) {
            Toast.makeText(this, R.string.service_record_blocked_spectrum, Toast.LENGTH_SHORT).show();
            return;
        }
        if (mAudioService instanceof IAudioRecordable) {
            try {
                mRecordingListener = new SessionRecordingListener();
                final RecordService recorder = getPreferredRecorder(mRecordingListener);
                ((IAudioRecordable) mAudioService).startRecord(recorder);
            } catch (final Throwable e) {
                Log.e(TAG, "Failed to start recording", e);
                mRecordingListener = null;
                final int message;

                if (!RadioPermissionHelper.hasRecordingPermissions(this)) {
                    message = R.string.record_permission_denied;
                } else if (e instanceof RecordError && ((RecordError) e).isCaptureDeferred()) {
                    message = R.string.record_open_app;
                } else {
                    message = R.string.record_start_failed;
                }

                Toast.makeText(this, message, Toast.LENGTH_LONG).show();
            }
        } else {
            Toast.makeText(this, R.string.service_record_unsupported, Toast.LENGTH_LONG).show();
        }
    }

    @Override
    public void stopRecord() {
        if (mAudioService instanceof IAudioRecordable) {
            ((IAudioRecordable) mAudioService).stopRecord();
        } else {
            Toast.makeText(this, R.string.service_record_unsupported, Toast.LENGTH_LONG).show();
        }
    }

    @Override
    public void addStateListener(@NonNull final StateListener listener) {
        mStateListeners.add(listener);
        listener.onStateUpdated(mState, RadioState.INITIAL_SNAPSHOT_MASK);
    }

    @Override
    public void removeStateListener(@NonNull final StateListener listener) {
        mStateListeners.remove(listener);
    }

    @Override
    public void addEventListener(@NonNull final EventListener listener) {
        mEventListeners.add(listener);
    }

    @Override
    public void removeEventListener(@NonNull final EventListener listener) {
        mEventListeners.remove(listener);

        if (mScan != null) {
            mScan.listeners.remove(listener);
        }
    }

    // --- Session & service teardown ---

    /**
     * Tears down the active FM playback/recording session and terminates {@code fmbin}
     * while keeping service-level listeners alive for bound UI clients.
     */
    private void stopPlaybackSession(final boolean gracefulTunerDisable) {
        mScan = null;
        cancelPendingScanRestore();
        final TunerStatus previousStatus = mState.getStatus();
        final boolean wasActive = mSessionActive
                || previousStatus != TunerStatus.IDLE
                || mAudioService != null
                || mAudioLifecycle != null;

        if (wasActive) {
            Log.i(TAG, "Stopping radio session: status=" + previousStatus + " graceful=" + gracefulTunerDisable);
        }

        mSessionActive = false;
        mSpectrumActive = false;
        mAppliedAutoAf = null;

        if (mState.isRecording() && mAudioService instanceof IAudioRecordable) {
            ((IAudioRecordable) mAudioService).stopRecord();
        }
        mNotifications.cancelRecordingProgress();

        if (mAudioLifecycle != null) {
            mAudioLifecycle.stop();
            mAudioLifecycle = null;
        } else if (mAudioService != null) {
            mAudioService.stopAudio();
        }
        mAudioService = null;

        if (mTunerDriver != null && wasActive) {
            if (gracefulTunerDisable
                    && (previousStatus == TunerStatus.ENABLED || previousStatus == TunerStatus.ENABLING)) {
                mTunerDriver.disable();
            } else {
                mTunerDriver.kill();
            }
        }

        int mode = 0;
        if (mState.isRecording()) {
            mode |= mState.applyRecordingStopped();
        }
        if (mState.getAudioOutput() != AudioOutput.HEADPHONES) {
            mode |= mState.applyAudioOutput(AudioOutput.HEADPHONES);
        }
        if (mState.getStatus() != TunerStatus.IDLE) {
            mode |= mState.applyStatus(TunerStatus.IDLE);
        }

        mLastNotifiedRecording = false;
        mWidgetSeeking = false;
        mMainHandler.removeCallbacks(mClearWidgetSeeking);
        setMediaSessionRemoteVolume(null);
        updateMediaSessionState(false, false);
        if (mode != 0) {
            onInternalStateChanged(mode);
        } else {
            sTunerActive = false;
            updateWidget();
        }

        if (mDiagnosticLogCollector != null) {
            mDiagnosticLogCollector.stop();
        }

        stopForeground(true);
        stopSelf();
    }

    private void startDiagnosticLogCollector() {
        if (mDiagnosticLogCollector == null) {
            mDiagnosticLogCollector = new DiagnosticLogCollector();
        }

        sActiveDiagnosticCollector = mDiagnosticLogCollector;
        mDiagnosticLogCollector.start();
    }

    private void releaseDiagnosticLogCollector() {
        if (mDiagnosticLogCollector != null) {
            mDiagnosticLogCollector.stop();

            if (sActiveDiagnosticCollector == mDiagnosticLogCollector) {
                sActiveDiagnosticCollector = null;
            }

            mDiagnosticLogCollector = null;
        }
    }

    @Override
    public void onDestroy() {
        mDestroyed = true;

        if (mSessionActive || mState.getStatus() != TunerStatus.IDLE || mAudioService != null || mAudioLifecycle != null) {
            stopPlaybackSession(false);
        } else if (mTunerDriver != null) {
            mTunerDriver.kill();
        }

        releaseDiagnosticLogCollector();

        if (mStorage != null) {
            mStorage.unregisterOnChangeListener(mPreferenceChangeListener);
        }

        if (getApplication() instanceof RFMApplication) {
            ((RFMApplication) getApplication()).removeVisibilityListener(mAppVisibilityListener);
        }

        if (mFavoriteController != null) {
            mFavoriteController.removeOnChangeListener(mFavoritesListener);
        }

        if (mMediaSession != null) {
            mMediaSession.setActive(false);
            mMediaSession.release();
            mMediaSession = null;
        }

        mStateListeners.clear();
        mEventListeners.clear();
        sTunerActive = false;

        super.onDestroy();
    }

    // --- FMEventCallback (marshaled to main looper) ---

    @Override
    public void onStatusChanged(@NonNull final TunerStatus status) {
        runOnMainThread(() -> {
            if (mDestroyed) {
                return;
            }
            if (!mSessionActive && status != TunerStatus.IDLE) {
                return;
            }

            Log.d(TAG, "Status changed: " + status);

            switch (status) {
                case INSTALLING:
                case LAUNCHING:
                case ENABLING:
                case DISABLING: {
                    onInternalStateChanged(mState.applyStatus(status));
                    break;
                }

                case INSTALLED: {
                    onInternalStateChanged(mState.applyStatus(TunerStatus.INSTALLED));
                    if (mTunerDriver != null) {
                        mTunerDriver.launch();
                    }
                    break;
                }

                case LAUNCHED: {
                    if (mStorage.isDiagnosticLoggingEnabled()) {
                        startDiagnosticLogCollector();
                    }

                    onInternalStateChanged(mState.applyStatus(TunerStatus.LAUNCHED));
                    if (mTunerDriver != null) {
                        mTunerDriverKind = mTunerDriver.getDriverKind();
                    }
                    attachAudioService(mTunerDriverKind);
                    if (mTunerDriver != null) {
                        mTunerDriver.enable();
                    }
                    break;
                }

                case ENABLED: {
                    mAppliedAutoAf = mStorage.isAutoAfEnabled();
                    if (mAudioLifecycle != null) {
                        mAudioLifecycle.onEnabled();
                    }
                    updateMediaSessionState(true, mState.isRecording());
                    if (mAudioService instanceof RoutingAudioService) {
                        mAudioService.pulsePlaybackActivity();
                    }
                    onInternalStateChanged(mState.applyStatus(TunerStatus.ENABLED));
                    break;
                }

                case ROOT_ACCESS_DENIED:
                case FATAL_ERROR: {
                    Log.e(TAG, "Session aborted with status=" + status);
                    mScan = null;
                    cancelPendingScanRestore();
                    mSpectrumActive = false;
                    mSessionActive = false;
                    mAppliedAutoAf = null;

                    if (mDiagnosticLogCollector != null) {
                        mDiagnosticLogCollector.stop();
                    }

                    updateMediaSessionState(false, false);
                    if (mAudioLifecycle != null) {
                        mAudioLifecycle.stop();
                        mAudioLifecycle = null;
                    } else if (mAudioService != null) {
                        mAudioService.stopAudio();
                    }
                    mAudioService = null;
                    if (mTunerDriver != null) {
                        mTunerDriver.kill();
                    }
                    onInternalStateChanged(mState.applyStatus(status));
                    stopForeground(true);
                    stopSelf();
                    break;
                }

                case IDLE: {
                    stopPlaybackSession(false);
                    break;
                }
            }
        });
    }

    @Override
    public void onFrequencyChanged(final int frequencyKhz) {
        runOnMainThread(() -> {
            if (mDestroyed || !mSessionActive || frequencyKhz <= 0) {
                return;
            }
            onInternalStateChanged(mState.applyFrequency(frequencyKhz));
        });
    }

    @Override
    public void onStatePatch(@NonNull final RadioStatePatch patch) {
        runOnMainThread(() -> {
            if (mDestroyed || !mSessionActive) {
                return;
            }
            onInternalStateChanged(mState.applyPatch(patch));
        });
    }

    // Only the main thread reads or changes scan ownership and listener membership.
    private final class Scan implements FMEventCallback.Scan {
        final Set<EventListener> listeners = new CopyOnWriteArraySet<>(mEventListeners);
        final int restoreFrequencyKhz;
        final long startToken;

        Scan(final int restoreFrequencyKhz, final long startToken) {
            this.restoreFrequencyKhz = restoreFrequencyKhz;
            this.startToken = startToken;
        }

        @Override public void onSearchProgress(final int count) {
            runOnMainThread(() -> {
                if (mDestroyed || mScan != this) {
                    return;
                }

                for (EventListener listener : listeners) {
                    listener.onSearchProgress(count);
                }
            });
        }

        @Override public void onSearchDone(@NonNull final int[] stations) {
            runOnMainThread(() -> {
                if (mDestroyed || mScan != this) {
                    return;
                }

                mScan = null;

                for (EventListener listener : listeners) {
                    listener.onSearchDone(stations);
                }

                if (stations.length == 0 && restoreFrequencyKhz > 0 && mScanRestoreToken == startToken) {
                    restorePreScanFrequency(restoreFrequencyKhz);
                }
            });
        }

        @Override public void onSearchFailed() {
            runOnMainThread(() -> {
                if (mDestroyed || mScan != this) {
                    return;
                }

                mScan = null;

                for (EventListener listener : listeners) {
                    listener.onSearchFailed();
                }

                if (restoreFrequencyKhz > 0 && mScanRestoreToken == startToken) {
                    restorePreScanFrequency(restoreFrequencyKhz);
                }
            });
        }
    }

    @Override
    public void onSpectrumPoint(final int frequencyKhz, final int rmssi, final int sinr) {
        runOnMainThread(() -> {
            if (mDestroyed) {
                return;
            }

            for (final EventListener listener : mEventListeners) {
                listener.onSpectrumPoint(frequencyKhz, rmssi, sinr);
            }
        });
    }

    @Override
    public void onSpectrumDone(final boolean cancelled) {
        runOnMainThread(() -> {
            mSpectrumActive = false;

            if (mDestroyed) {
                return;
            }

            for (final EventListener listener : mEventListeners) {
                listener.onSpectrumDone(cancelled);
            }
        });
    }

    @Override
    public void onInvalidAntennaError() {
        runOnMainThread(() -> {
            if (mDestroyed) {
                return;
            }
            for (final EventListener listener : mEventListeners) {
                listener.onInvalidAntennaError();
            }
        });
    }

    @Override
    public void onError(@NonNull final String message) {
        runOnMainThread(() -> {
            if (mDestroyed) {
                return;
            }
            for (final EventListener listener : mEventListeners) {
                listener.onTunerError(message);
            }
        });
    }

    static boolean shouldStopSessionOnNativeDisabled(
            final boolean destroyed,
            final boolean sessionActive,
            @NonNull final TunerStatus status
    ) {
        return !destroyed && sessionActive && status == TunerStatus.ENABLED;
    }

    @Override
    public void onTunerDisabled() {
        runOnMainThread(() -> {
            if (!shouldStopSessionOnNativeDisabled(mDestroyed, mSessionActive, mState.getStatus())) {
                return;
            }
            Log.w(TAG, "Native tuner reported unexpected disabled; stopping playback session");
            for (final EventListener listener : mEventListeners) {
                listener.onTunerError("FM tuner stopped unexpectedly");
            }
            stopPlaybackSession(false);
        });
    }

    @Override
    public void onUnexpectedExit(final int exitCode) {
        runOnMainThread(() -> {
            if (mDestroyed || !mSessionActive) {
                return;
            }
            final String message = "Native tuner process exited with code " + exitCode;
            for (final EventListener listener : mEventListeners) {
                listener.onTunerError(message);
            }
            stopPlaybackSession(false);
        });
    }

    // --- Centralized state side effects ---

    private static boolean isActiveStatus(@NonNull final TunerStatus status) {
        return status != TunerStatus.IDLE
                && status != TunerStatus.ROOT_ACCESS_DENIED
                && status != TunerStatus.FATAL_ERROR;
    }

    private void onInternalStateChanged(final int mode) {
        if (mode == 0) {
            return;
        }

        sTunerActive = isActiveStatus(mState.getStatus());

        if ((mode & RadioState.SET_FREQUENCY) != 0 && mState.getFrequency() > 0) {
            mStorage.setLastFrequency(mState.getFrequency());
            if (mWidgetSeeking) {
                mWidgetSeeking = false;
                mMainHandler.removeCallbacks(mClearWidgetSeeking);
            }
        }

        if ((mode & (
                RadioState.SET_FREQUENCY |
                RadioState.SET_PS |
                RadioState.SET_RT |
                RadioState.SET_PI |
                RadioState.SET_RT_PLUS |
                RadioState.SET_COUNTRY |
                RadioState.SET_PTY |
                RadioState.SET_TP |
                RadioState.SET_STEREO |
                RadioState.SET_RMSSI |
                RadioState.SET_SINR
        )) != 0 && mAudioService instanceof IAudioRecordable) {
            ((IAudioRecordable) mAudioService).updateRds(createRdsSnapshot(mState));
        }

        if (mState.getStatus() == TunerStatus.ENABLED) {
            final boolean recordingToggled =
                    (mode & RadioState.SET_RECORDING) != 0 && mLastNotifiedRecording != mState.isRecording();
            if (recordingToggled) {
                updateMediaSessionState(true, mState.isRecording());
            }
            if (
                    recordingToggled ||
                    (mode & (RadioState.SET_STATUS | RadioState.SET_FREQUENCY | RadioState.SET_PS | RadioState.SET_RT)) != 0
            ) {
                updateNotification();
            }
        }

        for (final StateListener listener : mStateListeners) {
            listener.onStateUpdated(mState, mode);
        }

        updateWidget();
    }

    protected void updateWidget() {
        if (mState == null) {
            return;
        }
        final String favoriteTitle = mFavoriteController != null
                ? mFavoriteController.getFavoriteTitle(mState.getFrequency())
                : null;
        RadioWidgetProvider.update(this, mState, favoriteTitle, mWidgetSeeking);
    }

    /**
     * Selects and attaches the audio service once after native launch resolves the backend.
     */
    private void attachAudioService(final TunerDriver resolvedDriver) {
        if (mAudioService != null || mAudioLifecycle != null) {
            return;
        }

        final AudioSelection selection = AudioSelection.resolve(resolvedDriver);
        Log.i(
                TAG,
                "Attaching audio path=" + selection.path()
                        + " driver=" + resolvedDriver
                        + " preRollSeconds=" + mStorage.getRecordingPreRollSeconds()
        );
        final boolean isHciQcom = resolvedDriver == TunerDriver.HCI_QCOM;
        final Runnable refreshAudioRoute = isHciQcom && mTunerDriver != null
                ? mTunerDriver::refreshAudioRoute
                : () -> {};
        final AudioService audioService;

        switch (selection.path()) {
            case QUALCOMM_ROUTED: {
                final AudioManager audioManager = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
                final QualcommRoutedAudio policy = new QualcommRoutedAudio(
                        audioManager,
                        !isHciQcom,
                        refreshAudioRoute
                );
                final RoutingAudioService routingAudio = new RoutingAudioService(this, policy, this::setCaptureActive);
                routingAudio.setRemoteVolumeHost(this::setMediaSessionRemoteVolume);
                audioService = routingAudio;
                break;
            }

            case SAMSUNG_ROUTED: {
                final AudioManager audioManager = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
                final SamsungS610Audio policy = new SamsungS610Audio(
                        audioManager,
                        (volume, completion) -> {
                            if (mTunerDriver != null) {
                                mTunerDriver.setVolume(volume, completion);
                            } else if (completion != null) {
                                completion.onFailed();
                            }
                        },
                        (usage, config) -> {
                            if (mTunerDriver != null) {
                                mTunerDriver.setForceUse(usage, config);
                            }
                        }
                );
                final RoutingAudioService routingAudio = new RoutingAudioService(this, policy, this::setCaptureActive);
                routingAudio.setRemoteVolumeHost(this::setMediaSessionRemoteVolume);
                audioService = routingAudio;
                break;
            }

            case PCM_LOOPBACK: {
                audioService = new LightAudioService(this, !isHciQcom, refreshAudioRoute);
                break;
            }

            case NONE:
            default: {
                audioService = null;
                break;
            }
        }

        mAudioService = audioService;

        if (audioService != null) {
            audioService.setPreRollSeconds(mStorage.getRecordingPreRollSeconds());
            audioService.setDisconnectBehavior(mStorage.getAudioDisconnectBehavior());

            audioService.setOnOutputChangedListener(output -> runOnMainThread(() -> {
                if (!mDestroyed && mState != null && output != null && output != mState.getAudioOutput()) {
                    onInternalStateChanged(mState.applyAudioOutput(output));
                }
            }));

            audioService.setOnDisconnectStopListener(() -> runOnMainThread(() -> {
                if (!mDestroyed && mState != null && isActiveStatus(mState.getStatus())) {
                    disable();
                }
            }));

            final AudioOutput initialOutput = audioService.getOutput();

            if (initialOutput != mState.getAudioOutput()) {
                onInternalStateChanged(mState.applyAudioOutput(initialOutput));
            }

            if (audioService instanceof IAudioRecordable) {
                ((IAudioRecordable) audioService).updateRds(createRdsSnapshot(mState));
            }

            mAudioLifecycle = new AudioLifecycle(selection, audioService::startAudio, audioService::stopAudio);
        } else {
            mAudioLifecycle = new AudioLifecycle(selection, () -> {}, () -> {});
        }
    }

    static RdsSnapshot createRdsSnapshot(final RadioState state) {
        return new RdsSnapshot(
                state.getFrequency(),
                state.getPs(),
                state.getRt(),
                state.getPi(),
                state.getRtPlus(),
                state.getCountry(),
                state.getPty(),
                state.hasTrafficProgramme(),
                state.isStereo(),
                state.getRmssi(),
                state.getSinr()
        );
    }

    /**
     * Returns preferred by user audio recorder (WAV / MP3 / Opus)
     * @return Recorder
     */
    private RecordService getPreferredRecorder(@NonNull final RecordingListener listener) {
        final RecordingFormat format = mStorage.getRecordingFormat();
        final int channels = mStorage.getRecordingChannels();
        final int kHz = mState.getFrequency() > 0 ? mState.getFrequency() : mStorage.getLastFrequency();
        final String pi = mState.getPi();

        final int sampleRate = mAudioService.getPcmFormat().sampleRateHz();

        switch (format) {
            case WAV:
                return new RecordRawService(this, kHz, pi, sampleRate, channels, listener);

            case OPUS:
                return new RecordOpusService(
                        this,
                        kHz,
                        pi,
                        sampleRate,
                        mStorage.getRecordingOpusBitrateKbps(),
                        channels,
                        listener
                );

            case MP3:
            default:
                return new RecordLameService(
                        this,
                        kHz,
                        pi,
                        sampleRate,
                        mStorage.getRecordingMp3BitrateKbps(),
                        channels,
                        listener
                );
        }
    }

    private void navigateThroughFavorite(final int direction) {
        final List<FavoriteStation> stations = mFavoriteController.getStationsInCurrentList();
        final int currentFrequency = mState.getFrequency() > 0
                ? mState.getFrequency()
                : mStorage.getLastFrequency();
        int currentPosition = -1;

        for (int i = 0; i < stations.size(); i++) {
            final FavoriteStation station = stations.get(i);
            if (station.getFrequency() == currentFrequency) {
                currentPosition = i;
                break;
            }
        }

        if (currentPosition < 0) {
            // If 0 - nowhere to iterate
            // If 1 - will always be the same
            if (stations.size() < 2) {
                return;
            }
            currentPosition = direction > 0 ? -1 : stations.size();
        }

        currentPosition += direction > 0 ? 1 : -1;

        if (currentPosition < 0 || currentPosition >= stations.size()) {
            currentPosition = 0;
        }

        setFrequency(stations.get(currentPosition).getFrequency());
    }

    private void onPreferenceChanged(final SharedPreferences prefs, final String key) {
        if (key == null) {
            return;
        }

        if (Storage.Key.RECORDING_PRE_ROLL_SECONDS.equals(key)) {
            if (mAudioService != null) {
                mAudioService.setPreRollSeconds(mStorage.getRecordingPreRollSeconds());
            }

            return;
        }

        if (Storage.Key.AUDIO_STOP_ON_DISCONNECT.equals(key)) {
            if (mAudioService != null) {
                mAudioService.setDisconnectBehavior(mStorage.getAudioDisconnectBehavior());
            }

            return;
        }

        if (Storage.Key.NOTIFICATION_SHOW_RDS.equals(key)) {
            if (mState != null && mState.getStatus() == TunerStatus.ENABLED) {
                updateNotification();
            }
            return;
        }

        if (Storage.Key.DIAGNOSTICS_LOGGING.equals(key)) {
            if (mStorage.isDiagnosticLoggingEnabled()) {
                if (mSessionActive && mState != null && isActiveStatus(mState.getStatus())) {
                    startDiagnosticLogCollector();
                }
            } else {
                releaseDiagnosticLogCollector();
            }

            return;
        }

        if (Storage.Key.RDS_AUTO_AF.equals(key) || Storage.Key.RECORDING_DISABLE_AUTO_AF.equals(key)) {
            syncEffectiveAutoAf();
            return;
        }

        if (mTunerDriver != null
                && mState != null
                && mState.getStatus() == TunerStatus.ENABLED
                && NativeTunerController.isTunerPreferenceKey(key)) {
            mTunerDriver.setupTunerByPreferences(new String[]{key});
        }
    }

    static boolean resolveEffectiveAutoAf(
            final boolean autoAfEnabled,
            final boolean recording,
            final boolean disableDuringRecording
    ) {
        return autoAfEnabled && !(recording && disableDuringRecording);
    }

    private void syncEffectiveAutoAf() {
        if (mTunerDriver == null || mState == null || mState.getStatus() != TunerStatus.ENABLED) {
            return;
        }

        if (mTunerDriverKind != null && mTunerDriverKind.hasKnownCapabilities() && !mTunerDriverKind.supportsAutoAf()) {
            return;
        }

        final boolean desired = resolveEffectiveAutoAf(
                mStorage.isAutoAfEnabled(),
                mState.isRecording(),
                mStorage.isRecordingDisableAutoAfEnabled()
        );

        if (mAppliedAutoAf != null && mAppliedAutoAf == desired) {
            return;
        }

        mAppliedAutoAf = desired;
        Log.i(TAG, "Updating Auto-AF: enabled=" + desired + " recording=" + mState.isRecording());
        mTunerDriver.setAutoAf(desired);
    }

    private void performButtonAction(@NonNull final ButtonAction action, final int direction) {
        final Direction dir = direction >= 0 ? Direction.UP : Direction.DOWN;

        switch (action) {
            case STEP: {
                jump(dir);
                break;
            }

            case FAVORITES: {
                navigateThroughFavorite(direction);
                break;
            }

            case SEEK:
            default: {
                hwSeek(dir);
                break;
            }
        }
    }

    private void createMediaSession() {
        mMediaSession = new MediaSessionCompat(this, "RFM");
        mMediaSession.setCallback(new MediaSessionCompat.Callback() {
            @Override
            public void onPlay() {
                enable();
            }

            @Override
            public void onPause() {
                disable();
            }

            @Override
            public void onStop() {
                disable();
            }

            @Override
            public void onSkipToNext() {
                performButtonAction(mStorage.getHeadsetButtonAction(), 1);
            }

            @Override
            public void onSkipToPrevious() {
                performButtonAction(mStorage.getHeadsetButtonAction(), -1);
            }

            @Override
            public void onCustomAction(final String action, final Bundle extras) {
                if (ACTION_RECORD_START.equals(action)) {
                    startRecord();
                } else if (ACTION_RECORD_STOP.equals(action)) {
                    stopRecord();
                }
            }
        }, mMainHandler);

        updateMediaSessionState(false, false);
    }

    private void updateMediaSessionState(final boolean playing, final boolean recording) {
        if (mMediaSession == null) {
            return;
        }

        if (
                mLastSessionPlaying != null &&
                mLastSessionPlaying == playing &&
                mLastSessionRecording != null &&
                mLastSessionRecording == recording
        ) {
            return;
        }

        mLastSessionPlaying = playing;
        mLastSessionRecording = recording;

        mMediaSession.setActive(playing);

        final PlaybackStateCompat.Builder builder = new PlaybackStateCompat.Builder()
                .setActions(
                        PlaybackStateCompat.ACTION_PLAY |
                        PlaybackStateCompat.ACTION_PLAY_PAUSE |
                        PlaybackStateCompat.ACTION_PAUSE |
                        PlaybackStateCompat.ACTION_STOP |
                        PlaybackStateCompat.ACTION_SKIP_TO_NEXT |
                        PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS
                )
                .setState(
                        playing ? PlaybackStateCompat.STATE_PLAYING : PlaybackStateCompat.STATE_PAUSED,
                        PlaybackStateCompat.PLAYBACK_POSITION_UNKNOWN,
                        playing ? 1f : 0f
                );

        if (playing && !recording) {
            builder.addCustomAction(
                    new PlaybackStateCompat.CustomAction.Builder(
                            ACTION_RECORD_START,
                            getString(R.string.menu_record),
                            R.drawable.ic_record_off
                    ).build()
            );
        }

        mMediaSession.setPlaybackState(builder.build());
    }

    private void setMediaSessionRemoteVolume(final VolumeProviderCompat provider) {
        runOnMainThread(() -> {
            if (mMediaSession == null) {
                return;
            }

            if (provider != null) {
                mMediaSession.setPlaybackToRemote(provider);
            } else {
                mMediaSession.setPlaybackToLocal(AudioManager.STREAM_MUSIC);
            }
        });
    }

    private void updateMediaSessionMetadata(final String title, final String subtitle) {
        if (mMediaSession == null) {
            return;
        }

        final String displayTitle = (title == null || title.isEmpty())
                ? getString(R.string.app_name)
                : title;
        final String displaySubtitle = (subtitle == null || subtitle.isEmpty())
                ? getString(R.string.app_name)
                : subtitle;

        if (Objects.equals(mLastSessionTitle, displayTitle) && Objects.equals(mLastSessionSubtitle, displaySubtitle)) {
            return;
        }

        mLastSessionTitle = displayTitle;
        mLastSessionSubtitle = displaySubtitle;

        mMediaSession.setMetadata(new MediaMetadataCompat.Builder()
                .putString(MediaMetadataCompat.METADATA_KEY_TITLE, displayTitle)
                .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, displaySubtitle)
                .build());
    }

    /**
     * Update foreground playback notification.
     */
    private void updateNotification() {
        final int frequency = mState.getFrequency();
        final boolean showRds = mStorage.isNotificationShowRds();
        final boolean recording = mState.isRecording();
        final String ps = mState.getPs();
        final String rt = mState.getRt();
        final String favoriteTitle = mFavoriteController.getFavoriteTitle(frequency);
        mLastNotifiedRecording = recording;

        final String frequencyLabel = getString(R.string.notification_mhz, frequency / 1000d);
        final String title = FMNotificationManager.formatPlaybackTitle(frequencyLabel, ps, favoriteTitle, showRds);
        final String body = FMNotificationManager.formatPlaybackBody(rt, showRds);
        updateMediaSessionMetadata(title, body);

        final Notification notification = mNotifications.buildPlayback(
                frequency,
                ps,
                rt,
                favoriteTitle,
                showRds,
                recording
        );

        ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification,
                foregroundType(Build.VERSION.SDK_INT, mCaptureActive)
        );
    }

    // The caller passes SDK_INT explicitly so the API boundaries can be tested on the JVM.
    @android.annotation.SuppressLint("InlinedApi")
    static int foregroundType(int sdk, boolean capturing) {
        if (sdk < Build.VERSION_CODES.Q) {
            return 0;
        }

        return ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK |
                (sdk >= Build.VERSION_CODES.R && capturing ? ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE : 0);
    }

    static boolean canOpenCapture(int sdk, boolean visible, boolean userAction) {
        return sdk < Build.VERSION_CODES.R || visible || userAction;
    }

    private void onAppBecameVisible() {
        if (
                mDestroyed ||
                !mSessionActive ||
                mState == null ||
                mState.getStatus() != TunerStatus.ENABLED ||
                !(mAudioService instanceof RoutingAudioService)
        ) {
            return;
        }

        ((RoutingAudioService) mAudioService).retryDeferredPreRoll();
    }

    private void setCaptureActive(boolean active) throws RecordError {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || mCaptureActive == active) {
            return;
        }

        if (
                active &&
                (
                    mDestroyed ||
                    !mSessionActive ||
                    !canOpenCapture(
                            Build.VERSION.SDK_INT,
                            ((RFMApplication) getApplication()).hasVisibleActivity(),
                            mRecordAction
                    )
                )
        ) {
            throw RecordError.captureDeferred("Open RFM Radio to start FM capture");
        }

        mCaptureActive = active;

        if (mDestroyed || !mSessionActive) {
            return;
        }

        try {
            updateNotification();
        } catch (RuntimeException denied) {
            mCaptureActive = false;
            Log.w(TAG, "Cannot update FM capture foreground type", denied);

            if (active) {
                throw RecordError.captureDeferred("Open RFM Radio and allow audio recording");
            }
        }
    }
}
