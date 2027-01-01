package com.vlad805.fmradio.service.fm.implementation;

import android.annotation.SuppressLint;
import android.content.Context;
import android.content.pm.PackageManager;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.BuildConfig;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.StereoMode;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.preferences.BandUtils;
import com.vlad805.fmradio.service.fm.FMEventCallback;
import com.vlad805.fmradio.service.fm.RadioStatePatch;
import com.vlad805.fmradio.service.fm.communication.NativeProcessSession;
import com.vlad805.fmradio.service.fm.communication.Request;

import java.io.BufferedReader;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

public final class NativeTunerController {
    private static final String TAG = "rfm/native";
    private static final String FMBIN_TAG = "fmbin";
    @SuppressLint("SdCardPath")
    private static final String APP_ROOT_PATH = "/data/data/" + BuildConfig.APPLICATION_ID + "/files/";
    private static final long DUPLICATE_TUNE_WINDOW_MS = 1500L;
    private static final int HCI_TUNE_TIMEOUT_MS = 4000;
    private static final long PROBE_TIMEOUT_MS = 5_000L;

    public static final class ProbeResult {
        public enum Status {
            OK,
            UNSUPPORTED,
            ROOT_DENIED,
            ERROR
        }

        private final Status mStatus;
        private final TunerDriver mDriver;
        private final String mErrorMessage;

        private ProbeResult(
                @NonNull final Status status,
                @NonNull final TunerDriver driver,
                @Nullable final String errorMessage
        ) {
            mStatus = status;
            mDriver = driver;
            mErrorMessage = errorMessage;
        }

        public static ProbeResult ok(@NonNull final TunerDriver driver) {
            return new ProbeResult(Status.OK, driver, null);
        }

        public static ProbeResult unsupported() {
            return new ProbeResult(Status.UNSUPPORTED, TunerDriver.NONE, null);
        }

        public static ProbeResult rootDenied() {
            return new ProbeResult(Status.ROOT_DENIED, TunerDriver.NONE, null);
        }

        public static ProbeResult error(@Nullable final String message) {
            return new ProbeResult(Status.ERROR, TunerDriver.NONE, message);
        }

        @NonNull
        public Status getStatus() {
            return mStatus;
        }

        @NonNull
        public TunerDriver getDriver() {
            return mDriver;
        }

        @Nullable
        public String getErrorMessage() {
            return mErrorMessage;
        }
    }

    private interface Callback<T> {
        void onResult(T result);

        default void onError(final Error e) {
        }
    }

    private static final class RootAccessDeniedError extends Error {
        RootAccessDeniedError(final String message) {
            super(message);
        }
    }

    private final Runnable mKillByName;
    private final Context mContext;
    private final Storage mStorage;
    private final Object mSessionLock = new Object();
    // Only launch workers take this lock. Never wait for root or a handshake on the UI thread.
    private final Object mLaunchLock = new Object();
    private volatile Callback<Void> mLaunchOwner;
    private FMEventCallback mEventCallback;
    private NativeProcessSession mNativeSession;
    private boolean mDisableRequested;
    private volatile TunerDriver mDriverKind;
    private int mLastRequestedFrequencyKhz = Integer.MIN_VALUE;
    private long mLastRequestedFrequencyAtMs = 0L;

    public NativeTunerController(final Context context, final TunerDriver detectedDriver) {
        this(context, detectedDriver, Storage.get(context), null);
    }

    NativeTunerController(
            final Context context, final TunerDriver detectedDriver,
            final Storage storage, final Runnable killByName
    ) {
        mKillByName = killByName != null
                ? killByName
                : () -> Utils.runAsRoot("killall " + getBinaryName() + " 1>/dev/null 2>/dev/null");
        mContext = context;
        mStorage = storage;
        mDriverKind = detectedDriver;
    }

    public TunerDriver getDriverKind() {
        return mDriverKind;
    }

    public void refreshAudioRoute() {
        if (mDriverKind == TunerDriver.HCI_QCOM) {
            sendCommand(new Request("slimbus 0", 2000));
            sendCommand(new Request("slimbus 1", 2000));
        }
    }

    public void setVolume(final int volume) {
        setVolume(volume, null);
    }

    public void setForceUse(final int usage, final int config) {
        sendCommand(new Request("set_force_use " + usage + " " + config));
    }

    public void setVolume(
            final int volume,
            final com.vlad805.fmradio.service.audio.SamsungS610Audio.HardwareVolumeController.Completion completion
    ) {
        sendCommand(new Request("set_volume " + volume)
                .onResponse(data -> {
                    if (completion == null) {
                        return;
                    }
                    if (isOkResponse(data)) {
                        completion.onApplied(volume);
                    } else {
                        completion.onFailed();
                    }
                })
                .onError(error -> {
                    if (completion != null) {
                        completion.onFailed();
                    }
                }));
    }

    public void setEventListener(final FMEventCallback callback) {
        mEventCallback = callback;
    }

    public boolean isInstalled() {
        final File binary = new File(getBinaryPath());
        return binary.isFile() && binary.canExecute();
    }

    public boolean isObsolete() {
        final int binaryVersion = mStorage.getNativeBinaryVersion();
        final long installedApkUpdateTime = mStorage.getBinaryApkUpdateTime();
        final long currentApkUpdateTime = getApkLastUpdateTime();

        return (
                BuildConfig.DEBUG ||
                binaryVersion != BuildConfig.VERSION_CODE ||
                (currentApkUpdateTime > 0L && installedApkUpdateTime != currentApkUpdateTime)
        );
    }

    public void install() {
        notifyStatus(TunerStatus.INSTALLING);
        installNativeBinary(new Callback<>() {
            @Override
            public void onResult(final Void result) {
                notifyStatus(TunerStatus.INSTALLED);
            }

            @Override
            public void onError(final Error error) {
                Log.e(TAG, "Failed to install native binary", error);
                notifyStatus(TunerStatus.FATAL_ERROR);
            }
        });
    }

    public void prepareBinary() {
        final File binary = new File(getBinaryPath());
        if (binary.isFile() && !isObsolete()) {
            if (ensureNativeBinaryExecutable(binary)) {
                notifyStatus(TunerStatus.INSTALLED);
            } else {
                Log.e(TAG, "Failed to restore native binary permissions: " + binary);
                notifyStatus(TunerStatus.FATAL_ERROR);
            }
            return;
        }

        install();
    }

    public void launch() {
        notifyStatus(TunerStatus.LAUNCHING);
        launchImpl(new Callback<>() {
            @Override
            public void onResult(final Void result) {
                notifyStatus(TunerStatus.LAUNCHED);
            }

            @Override
            public void onError(final Error e) {
                Log.e(TAG, "Failed to launch native tuner", e);
                notifyStatus(e instanceof RootAccessDeniedError
                        ? TunerStatus.ROOT_ACCESS_DENIED
                        : TunerStatus.FATAL_ERROR);
            }
        });
    }

    public void kill() {
        final NativeProcessSession session;
        synchronized (mSessionLock) {
            mLaunchOwner = null;
            session = mNativeSession;
            mNativeSession = null;
            mDisableRequested = true;
        }
        if (session != null) {
            stopSessionAsync(session, null);
        }
        invalidateDuplicateTuneFilter();
    }

    public void enable() {
        synchronized (mSessionLock) {
            mDisableRequested = false;
        }
        invalidateDuplicateTuneFilter();
        notifyStatus(TunerStatus.ENABLING);
        enableImpl(new Callback<>() {
            @Override
            public void onResult(final Void result) {
                notifyStatus(TunerStatus.ENABLED);
            }

            @Override
            public void onError(final Error error) {
                notifyError(error.getMessage() != null ? error.getMessage() : "Failed to enable tuner");
                notifyStatus(TunerStatus.IDLE);
            }
        });
    }

    /**
     * Cleanly disables the FM hardware and terminates the native {@code fmbin} process
     * so no root process lingers while the bound service sits in {@link TunerStatus#IDLE}.
     */
    public void disable() {
        final NativeProcessSession session;
        synchronized (mSessionLock) {
            session = mNativeSession;
            if (session != null) {
                mDisableRequested = true;
            }
        }
        if (session == null) {
            return;
        }
        invalidateDuplicateTuneFilter();
        session.send(new Request("disable", 5000)
                .onResponse(result -> detachAndStopSession(session))
                .onError(error -> {
                    Log.e(TAG, "Failed to disable native tuner", error);
                    detachAndStopSession(session);
                }));
    }

    private void invalidateDuplicateTuneFilter() {
        mLastRequestedFrequencyKhz = Integer.MIN_VALUE;
        mLastRequestedFrequencyAtMs = 0L;
    }

    public void setFrequency(final int kHz) {
        if (mDriverKind == TunerDriver.HCI_QCOM) {
            final long now = System.currentTimeMillis();

            if (mLastRequestedFrequencyKhz == kHz && now - mLastRequestedFrequencyAtMs < DUPLICATE_TUNE_WINDOW_MS) {
                return;
            }

            mLastRequestedFrequencyKhz = kHz;
            mLastRequestedFrequencyAtMs = now;
        }

        final int timeout = mDriverKind == TunerDriver.HCI_QCOM
                ? HCI_TUNE_TIMEOUT_MS
                : 1000;
        sendCommand(new Request("setfreq " + kHz, timeout)
                .onResponse(data -> {
                    if (!isOkResponse(data)) {
                        invalidateDuplicateTuneFilter();
                        notifyError("Failed to tune to " + kHz + " kHz");
                        return;
                    }

                    // HCI publishes the confirmed frequency and atomic station metadata reset
                    // via its TUNE_STATUS state patch; do not fake success on dispatch ACK.
                    if (mDriverKind != TunerDriver.HCI_QCOM) {
                        notifyFrequencyChanged(kHz);
                    }
                })
                .onError(error -> {
                    invalidateDuplicateTuneFilter();
                    notifyError(error.getMessage() != null ? error.getMessage() : "Failed to tune");
                }));
    }

    public void jump(final int direction) {
        invalidateDuplicateTuneFilter();
        final int timeout = mDriverKind == TunerDriver.HCI_QCOM
                ? HCI_TUNE_TIMEOUT_MS
                : 1500;
        sendCommand(new Request("jump " + direction, timeout)
                .onResponse(data -> {
                    final int result = Utils.parseInt(data);
                    if (result < 0 || result == Integer.MAX_VALUE) {
                        notifyError("Error while jumping");
                        return;
                    }
                    // Qualcomm V4L2, RTC6226 and HCI publish the actual frequency and atomic
                    // metadata reset in their tune-event state patch; do not fake from reply.
                    if (
                            result > 0 &&
                            mDriverKind != TunerDriver.V4L2_QCOM &&
                            mDriverKind != TunerDriver.V4L2_RTC6226 &&
                            mDriverKind != TunerDriver.HCI_QCOM
                    ) {
                        notifyFrequencyChanged(result);
                    }
                })
                .onError(error -> notifyError(
                        error.getMessage() != null ? error.getMessage() : "Error while jumping"
                )));
    }

    public void hwSeek(final int direction) {
        invalidateDuplicateTuneFilter();
        sendCommand(new Request("seekhw " + direction, 4000).onResponse(data -> {
            if (data == null || !data.startsWith("ok")) {
                notifyError("Error while hwSeek: " + data);
            }
        }));
    }

    public void hwSearch(final FMEventCallback.Scan scan) {
        invalidateDuplicateTuneFilter();
        // HCI can spend 2 s draining cancellation, then 2 s waiting for the band edge.
        // Allow one more command window for transport, scheduling and the bridge.
        final int timeout = mDriverKind == TunerDriver.HCI_QCOM ? 6000 : 4000;
        sendCommand(
                new Request("searchhw", timeout, scan)
                        .onResponse(data -> {
                            if (!isOkResponse(data)) {
                                scan.onSearchFailed();
                            }
                        })
                        .onError(error -> scan.onSearchFailed())
        );
    }

    public void cancelHwSearch() {
        cancelHwSearch(null);
    }

    public void cancelHwSearch(@Nullable final Runnable onCompleted) {
        final Request request = new Request("search_cancel", 3000);

        if (onCompleted != null) {
            request.onResponse(data -> onCompleted.run())
                    .onError(error -> onCompleted.run());
        }

        sendCommand(request);
    }

    public void startSpectrum() {
        invalidateDuplicateTuneFilter();
        sendCommand(new Request("spectrum", 4000)
                .onResponse(data -> {
                    if (!isOkResponse(data)) {
                        notifySpectrumDone(true);
                    }
                })
                .onError(error -> notifySpectrumDone(true)));
    }

    public void cancelSpectrum() {
        sendCommand(new Request("spectrum_cancel", 5000));
    }

    public void setExtendedSignalInfo(final boolean enabled) {
        sendCommand(new Request("extended_signal_info " + (enabled ? "1" : "0")));
    }

    public void setAutoAf(final boolean enabled) {
        sendCommand(new Request("auto_af " + (enabled ? "1" : "0")));
    }

    private void applyStereoMode(final StereoMode mode) {
        final String argument = TunerCommandFormat.stereoArgument(mDriverKind, mode);

        sendCommand(new Request("set_stereo " + argument, 3000).onResponse(result -> {
            if (!isOkResponse(result)) {
                notifyError("Failed to set stereo mode: " + result);
            }
        }).onError(error -> notifyError("Failed to set stereo mode: " + error.getMessage())));
    }

    public void applyPreference(final String key, final String value) {
        if (!TunerCommandFormat.shouldApplyPreference(mDriverKind, key)) {
            return;
        }

        switch (key) {
            case Storage.Key.TUNER_REGION:
                sendCommand(new Request("set_region " + TunerCommandFormat.regionName(Utils.parseInt(value))));
                break;
            case Storage.Key.TUNER_SPACING:
                sendCommand(new Request("set_spacing " + TunerCommandFormat.spacingKhz(Utils.parseInt(value))));
                break;
            case Storage.Key.TUNER_SOFT_MUTE:
                sendCommand(new Request("set_soft_mute " + value));
                break;
            case Storage.Key.TUNER_NOTCH_FILTER:
                sendCommand(new Request("set_notch_filter " + value));
                break;
            case Storage.Key.TUNER_SIGNAL_THRESHOLD:
                sendCommand(new Request(
                        "set_signal_threshold " + TunerCommandFormat.signalThresholdName(value)
                ));
                break;
            case Storage.Key.TUNER_ANTENNA:
                sendCommand(new Request("set_antenna " + value).onResponse(str -> {
                    if (str.startsWith("ERR_UNV_ANT")) {
                        notifyInvalidAntennaError();
                    }
                }));
                break;
            case Storage.Key.RDS_AUTO_AF:
                sendCommand(new Request("auto_af " + value));
                break;
        }
    }

    public static boolean isTunerPreferenceKey(final String key) {
        if (key == null) {
            return false;
        }
        switch (key) {
            case Storage.Key.TUNER_REGION:
            case Storage.Key.TUNER_SPACING:
            case Storage.Key.TUNER_STEREO_MODE:
            case Storage.Key.TUNER_SOFT_MUTE:
            case Storage.Key.TUNER_NOTCH_FILTER:
            case Storage.Key.TUNER_SIGNAL_THRESHOLD:
            case Storage.Key.TUNER_ANTENNA:
            case Storage.Key.RDS_AUTO_AF:
                return true;
            default:
                return false;
        }
    }

    public void setupTunerByPreferences(final String[] changed) {
        for (final String key : changed) {
            String value = null;
            switch (key) {
                case Storage.Key.TUNER_REGION: {
                    value = String.valueOf(mStorage.getRegion());
                    break;
                }
                case Storage.Key.TUNER_STEREO_MODE: {
                    applyStereoMode(mStorage.getStereoMode());
                    break;
                }
                case Storage.Key.TUNER_SOFT_MUTE: {
                    value = mStorage.isSoftMuteEnabled() ? "1" : "0";
                    break;
                }
                case Storage.Key.TUNER_NOTCH_FILTER: {
                    value = String.valueOf(mStorage.getNotchFilter());
                    break;
                }
                case Storage.Key.TUNER_SIGNAL_THRESHOLD: {
                    value = mStorage.getSignalThreshold();
                    break;
                }
                case Storage.Key.TUNER_SPACING: {
                    applyPreference(key, String.valueOf(mStorage.getSpacing()));
                    if (mDriverKind.needsStereoAfterSpacing()) {
                        applyStereoMode(mStorage.getStereoMode());
                    }
                    break;
                }
                case Storage.Key.TUNER_ANTENNA: {
                    value = String.valueOf(mStorage.getAntenna());
                    break;
                }
                case Storage.Key.RDS_AUTO_AF: {
                    value = mStorage.isAutoAfEnabled() ? "1" : "0";
                    break;
                }
            }

            if (value != null) {
                applyPreference(key, value);
            }
        }
    }

    private void launchImpl(final Callback<Void> callback) {
        synchronized (mSessionLock) {
            mLaunchOwner = callback;
        }

        new Thread(() -> {
            synchronized (mLaunchLock) {
                if (mLaunchOwner == callback) {
                    launchWorker(callback);
                }
            }
        }, "NativeTunerLaunch").start();
    }

    private void launchWorker(final Callback<Void> callback) {
        if (Utils.runAsRoot("true") != 0) {
            failLaunch(callback, new RootAccessDeniedError("Root access was not granted"));
            return;
        }

        final NativeProcessSession previousSession;

        synchronized (mSessionLock) {
            if (mLaunchOwner != callback) {
                return;
            }

            previousSession = mNativeSession;
            mNativeSession = null;
        }

        if (previousSession != null) {
            previousSession.stop(5000L);
        }

        killRunningBinary();
        Utils.sleep(150);

        if (mLaunchOwner != callback) {
            return;
        }

        final NativeProcessSession session;

        try {
            session = startNativeProcess(5000L);
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
            failLaunch(callback, "Native tuner launch was interrupted", e);
            return;
        } catch (final IOException e) {
            failLaunch(callback, "Failed to launch native tuner process", e);
            return;
        }

        // Publish only after the handshake. A cancelled worker closes its own process.
        final boolean cancelled;

        synchronized (mSessionLock) {
            cancelled = mLaunchOwner != callback;

            if (!cancelled) {
                mNativeSession = session;
                mDisableRequested = false;
            }
        }

        if (cancelled) {
            session.stop(5000L);
            return;
        }

        final String backend = session.getNativeBackend();
        // Prefer the root helper's reported backend when available: SELinux may hide
        // /sys/class/video4linux/radio0/name from the unprivileged app process.
        final TunerDriver resolvedDriver = TunerDriverDetector.resolveNativeBackend(mDriverKind, backend);

        if (
                backend != null &&
                !backend.trim().isEmpty() &&
                !"none".equalsIgnoreCase(backend.trim()) &&
                TunerDriverDetector.fromNativeBackend(backend) == null
        ) {
            Log.w(TAG, "Unknown native backend token '" + backend + "', keeping " + mDriverKind);
        }

        mDriverKind = resolvedDriver;
        mStorage.setDetectedBackend(resolvedDriver.name());

        if (mDriverKind == TunerDriver.NONE) {
            failLaunch(callback, "Native tuner reported unsupported backend 'none'", null);
            return;
        }

        // Legacy initialization can spend six seconds waiting for fm_dl,
        // followed by device stabilization delays and the native response delay.
        session.send(new Request("init", 10000)
                .onResponse(data -> {
                    if (isOkResponse(data)) {
                        if (mLaunchOwner == callback) {
                            callback.onResult(null);
                        }
                    } else {
                        failLaunch(callback, "Failed to initialize tuner: " + data, null);
                    }
                })
                .onError(error -> failLaunch(callback, "Native tuner did not respond to init", error))
        );
    }

    private void failLaunch(
            final Callback<Void> callback,
            final String message,
            final Throwable cause
    ) {
        failLaunch(callback, new Error(message, cause));
    }

    private void failLaunch(
            final Callback<Void> callback,
            final Error error
    ) {
        final NativeProcessSession session;

        synchronized (mSessionLock) {
            if (mLaunchOwner != callback) {
                return;
            }

            session = mNativeSession;
            mNativeSession = null;
            mDisableRequested = true;
        }

        if (session == null) {
            callback.onError(error);
        } else {
            stopSessionAsync(session, result -> {
                if (mLaunchOwner == callback) {
                    callback.onError(error);
                }
            });
        }
    }

    private void enableImpl(final Callback<Void> callback) {
        final int region = mStorage.getRegion();
        final int frequency = getStartupFrequency(region);
        final int spacing = mStorage.getSpacing();
        final StereoMode stereo = mStorage.getStereoMode();
        final int antenna = mStorage.getAntenna();
        final boolean autoAf = mStorage.isAutoAfEnabled();
        final boolean softMute = mStorage.isSoftMuteEnabled();
        final int notchFilter = mStorage.getNotchFilter();
        final String signalThreshold = mStorage.getSignalThreshold();

        final String command = TunerCommandFormat.enable(
                mDriverKind,
                frequency,
                region,
                spacing,
                stereo,
                softMute,
                antenna,
                autoAf
        );
        sendCommand(new Request(command, 5000).onResponse(result -> {
            if (!isOkResponse(result)) {
                callback.onError(new Error("Failed to enable tuner: " + result));
                return;
            }
            if (
                    notchFilter != Storage.DEFAULT_NOTCH_FILTER &&
                    TunerCommandFormat.shouldApplyPreference(mDriverKind, Storage.Key.TUNER_NOTCH_FILTER)
            ) {
                applyPreference(Storage.Key.TUNER_NOTCH_FILTER, String.valueOf(notchFilter));
            }
            if (!Storage.DEFAULT_SIGNAL_THRESHOLD.equals(signalThreshold)) {
                applyPreference(Storage.Key.TUNER_SIGNAL_THRESHOLD, signalThreshold);
            }
            callback.onResult(null);
        }).onError(error -> callback.onError(new Error("Failed to enable tuner", error))));
    }

    private void detachAndStopSession(final NativeProcessSession session) {
        synchronized (mSessionLock) {
            if (mNativeSession == session) {
                mNativeSession = null;
            }
        }
        stopSessionAsync(session, null);
    }

    private void stopSessionAsync(final NativeProcessSession session, final Callback<Void> callback) {
        new Thread(() -> {
            final boolean stopped = session.stop(5000L);
            synchronized (mSessionLock) {
                if (mNativeSession == session) {
                    mNativeSession = null;
                }
            }
            if (!stopped) {
                // stop() exhausted this helper's shutdown and PID-specific escalation.
                Log.e(TAG, "Native session did not stop. Leaving other helpers untouched.");
            }
            if (callback != null) {
                callback.onResult(null);
            }
        }, "NativeTunerStop").start();
    }

    private void sendCommand(final Request request) {
        final NativeProcessSession session;
        synchronized (mSessionLock) {
            session = mNativeSession;
        }
        if (session == null) {
            request.fireError(new IOException("Native process is not running"));
            return;
        }
        session.send(request);
    }

    private NativeProcessSession startNativeProcess(final long timeoutMs) throws IOException, InterruptedException {
        final NativeProcessSession session = createNativeSession();
        session.start(timeoutMs);
        return session;
    }

    private NativeProcessSession createNativeSession() {
        final NativeProcessSession[] sessionHolder = new NativeProcessSession[1];
        final NativeProcessSession session = new NativeProcessSession(
                getBinaryPath(),
                new FMEventCallback() {
                    @Override
                    public void onStatusChanged(@NonNull final TunerStatus status) {
                        notifyStatus(status);
                    }

                    @Override
                    public void onFrequencyChanged(final int frequencyKhz) {
                        notifyFrequencyChanged(frequencyKhz);
                    }

                    @Override
                    public void onStatePatch(@NonNull final RadioStatePatch patch) {
                        final FMEventCallback callback = mEventCallback;
                        if (callback != null) {
                            callback.onStatePatch(patch);
                        }
                    }

                    @Override
                    public void onSpectrumPoint(final int frequencyKhz, final int rmssi, final int sinr) {
                        final FMEventCallback callback = mEventCallback;

                        if (callback != null) {
                            callback.onSpectrumPoint(frequencyKhz, rmssi, sinr);
                        }
                    }

                    @Override
                    public void onSpectrumDone(final boolean cancelled) {
                        final FMEventCallback callback = mEventCallback;

                        if (callback != null) {
                            callback.onSpectrumDone(cancelled);
                        }
                    }

                    @Override
                    public void onInvalidAntennaError() {
                        notifyInvalidAntennaError();
                    }

                    @Override
                    public void onError(@NonNull final String message) {
                        notifyError(message);
                    }

                    @Override
                    public void onTunerDisabled() {
                        handleNativeDisabled(sessionHolder[0]);
                    }

                    @Override
                    public void onUnexpectedExit(final int exitCode) {
                        handleUnexpectedNativeExit(sessionHolder[0], exitCode);
                    }
                },
                exitCode -> handleUnexpectedNativeExit(sessionHolder[0], exitCode)
        );
        sessionHolder[0] = session;
        return session;
    }

    private void handleNativeDisabled(final NativeProcessSession session) {
        final boolean shouldNotify;
        synchronized (mSessionLock) {
            shouldNotify = shouldForwardNativeDisabled(mNativeSession == session, mDisableRequested);
        }
        if (!shouldNotify) {
            return;
        }
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onTunerDisabled();
        }
    }

    static boolean shouldForwardNativeDisabled(
            final boolean isCurrentSession,
            final boolean disableRequested
    ) {
        return isCurrentSession && !disableRequested;
    }

    private void handleUnexpectedNativeExit(final NativeProcessSession session, final int exitCode) {
        final boolean wasCurrent;
        synchronized (mSessionLock) {
            wasCurrent = (mNativeSession == session);
            if (wasCurrent) {
                mNativeSession = null;
            }
        }
        if (!wasCurrent) {
            return;
        }
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onUnexpectedExit(exitCode);
        }
    }

    private void notifyStatus(@NonNull final TunerStatus status) {
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onStatusChanged(status);
        }
    }

    private void notifyFrequencyChanged(final int frequencyKhz) {
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onFrequencyChanged(frequencyKhz);
        }
    }

    private void notifySpectrumDone(final boolean cancelled) {
        final FMEventCallback callback = mEventCallback;

        if (callback != null) {
            callback.onSpectrumDone(cancelled);
        }
    }

    private void notifyInvalidAntennaError() {
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onInvalidAntennaError();
        }
    }

    private void notifyError(@NonNull final String message) {
        final FMEventCallback callback = mEventCallback;
        if (callback != null) {
            callback.onError(message);
        }
    }

    private String getBinaryName() {
        return "fmbin-" + Utils.determineArch();
    }

    private String getBinaryPath() {
        return APP_ROOT_PATH + getBinaryName();
    }

    @SuppressWarnings("ResultOfMethodCallIgnored")
    private void installNativeBinary(final Callback<Void> callback) {
        final File dir = new File(APP_ROOT_PATH);
        if (!dir.exists()) {
            dir.mkdirs();
        }

        try {
            if (!copyBinary()) {
                callback.onError(new Error("Error while copy binary"));
                return;
            }
        } catch (final FileNotFoundException e) {
            Utils.runAsRoot("killall " + getBinaryName());
            try {
                if (!copyBinary()) {
                    callback.onError(new Error("Error while copy binary after kill busy binary"));
                    return;
                }
            } catch (final FileNotFoundException e2) {
                callback.onError(new Error("Error while copy binary after kill busy binary"));
                return;
            }
        }

        if (!ensureNativeBinaryExecutable(new File(getBinaryPath()))) {
            callback.onError(new Error("Failed to make native binary executable"));
            return;
        }

        mStorage.setNativeBinaryVersion(BuildConfig.VERSION_CODE);
        mStorage.setBinaryApkUpdateTime(getApkLastUpdateTime());
        callback.onResult(null);
    }

    private long getApkLastUpdateTime() {
        try {
            return mContext.getPackageManager()
                    .getPackageInfo(mContext.getPackageName(), 0)
                    .lastUpdateTime;
        } catch (final PackageManager.NameNotFoundException e) {
            return 0L;
        }
    }

    private boolean ensureNativeBinaryExecutable(final File binary) {
        try {
            //noinspection OctalInteger
            Os.chmod(binary.getAbsolutePath(), 0755);
            return binary.isFile() && binary.canExecute();
        } catch (final ErrnoException | SecurityException e) {
            Log.e(TAG, "Failed to chmod native binary: " + binary, e);
            return false;
        }
    }

    private void killRunningBinary() {
        mKillByName.run();
    }

    @SuppressWarnings("BooleanMethodIsAlwaysInverted")
    private boolean copyBinary() throws FileNotFoundException {
        return copyAsset(getBinaryName(), getBinaryPath());
    }

    @SuppressWarnings("ResultOfMethodCallIgnored")
    private boolean copyAsset(final String fromAssetPath, final String toPath) throws FileNotFoundException {
        try {
            final InputStream in = mContext.getAssets().open(fromAssetPath);
            final File targetPath = new File(toPath);

            if (targetPath.exists()) {
                targetPath.delete();
            }

            targetPath.createNewFile();
            final OutputStream out = new FileOutputStream(toPath);

            final byte[] buffer = new byte[1024];
            int read;
            while ((read = in.read(buffer)) != -1) {
                out.write(buffer, 0, read);
            }

            in.close();
            out.flush();
            out.close();
            return true;
        } catch (final IOException e) {
            if (e instanceof FileNotFoundException) {
                throw (FileNotFoundException) e;
            }
            e.printStackTrace();
            return false;
        }
    }

    private static boolean isOkResponse(final String response) {
        return response != null && response.startsWith("ok");
    }

    private int getStartupFrequency(final int region) {
        final int savedFrequency = mStorage.getLastFrequency();
        final BandUtils.BandLimit band = BandUtils.getBandLimit(region, TunerDriverDetector.getTunerDriver(mContext));

        return Math.max(band.lower, Math.min(savedFrequency, band.upper));
    }

    /**
     * Installs {@code fmbin} if needed and executes {@code fmbin --probe} under {@code su}
     * to detect the FM backend with root privileges. Persists the resolved driver when supported.
     */
    @NonNull
    public static ProbeResult probeDevice(@NonNull final Context context) {
        final Context appContext = context.getApplicationContext();
        final NativeTunerController controller = new NativeTunerController(appContext, TunerDriver.NONE);

        final String installError = controller.prepareBinarySync();
        if (installError != null) {
            return ProbeResult.error(installError);
        }

        final String binaryPath = controller.getBinaryPath();
        Process process = null;

        try {
            process = new ProcessBuilder("su").start();
            final Process running = process;
            final String[] probeLine = new String[1];

            final Thread stderrThread = new Thread(() -> {
                try (BufferedReader err = new BufferedReader(
                        new InputStreamReader(running.getErrorStream(), StandardCharsets.UTF_8)
                )) {
                    String line;
                    while ((line = err.readLine()) != null) {
                        Log.d(FMBIN_TAG, line);
                    }
                } catch (final IOException ignored) {
                }
            }, "ProbeStderr");
            stderrThread.setDaemon(true);
            stderrThread.start();

            final Thread stdoutThread = new Thread(() -> {
                try (BufferedReader out = new BufferedReader(
                        new InputStreamReader(running.getInputStream(), StandardCharsets.UTF_8)
                )) {
                    String line;
                    while ((line = out.readLine()) != null) {
                        final String trimmed = line.trim();
                        if (!trimmed.isEmpty()) {
                            probeLine[0] = trimmed;
                        }
                    }
                } catch (final IOException ignored) {
                }
            }, "ProbeStdout");
            stdoutThread.setDaemon(true);
            stdoutThread.start();

            try (DataOutputStream os = new DataOutputStream(running.getOutputStream())) {
                os.writeBytes("exec \"" + binaryPath + "\" --probe\n");
                os.flush();
            }

            final long deadline = System.currentTimeMillis() + PROBE_TIMEOUT_MS;
            int exitCode = -1;
            boolean exited = false;

            while (System.currentTimeMillis() < deadline) {
                try {
                    exitCode = running.exitValue();
                    exited = true;
                    break;
                } catch (final IllegalThreadStateException ignored) {
                    Thread.sleep(40L);
                }
            }

            if (!exited) {
                running.destroy();
                return ProbeResult.error("Probe timed out");
            }

            stdoutThread.join(500L);
            stderrThread.join(200L);

            final ProbeResult result = parseProbeOutput(probeLine[0], exitCode);
            if (result.getStatus() == ProbeResult.Status.OK) {
                Storage.get(appContext).setDetectedBackend(result.getDriver().name());
            }
            return result;
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
            if (process != null) {
                process.destroy();
            }
            return ProbeResult.error("Probe interrupted");
        } catch (final IOException | SecurityException e) {
            Log.e(TAG, "Failed to run fmbin --probe", e);
            return ProbeResult.rootDenied();
        }
    }

    @NonNull
    static ProbeResult parseProbeOutput(@Nullable final String stdoutLine, final int exitCode) {
        if (stdoutLine != null && !stdoutLine.trim().isEmpty()) {
            final String backend = stdoutLine.trim().toLowerCase(Locale.US);
            if ("none".equals(backend)) {
                return ProbeResult.unsupported();
            }

            final TunerDriver driver = TunerDriverDetector.fromNativeBackend(backend);
            if (driver != null && driver != TunerDriver.NONE) {
                return ProbeResult.ok(driver);
            }

            if (exitCode == 0) {
                return ProbeResult.error("Unknown backend: " + backend);
            }
        }

        if (exitCode != 0) {
            return ProbeResult.rootDenied();
        }

        return ProbeResult.error("Empty probe output");
    }

    @Nullable
    private String prepareBinarySync() {
        final File binary = new File(getBinaryPath());
        if (binary.isFile() && !isObsolete()) {
            if (ensureNativeBinaryExecutable(binary)) {
                return null;
            }
            return "Failed to restore native binary permissions";
        }

        final String[] errorHolder = new String[1];
        installNativeBinary(new Callback<>() {
            @Override
            public void onResult(final Void result) {
            }

            @Override
            public void onError(final Error error) {
                errorHolder[0] = error.getMessage() != null
                        ? error.getMessage()
                        : "Failed to install native binary";
            }
        });
        return errorHolder[0];
    }
}
