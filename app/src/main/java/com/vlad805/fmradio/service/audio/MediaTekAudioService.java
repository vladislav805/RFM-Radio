package com.vlad805.fmradio.service.audio;

import android.content.Context;
import android.media.AudioManager;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.widget.Toast;

import com.vlad805.fmradio.R;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Hostless FM loopback. Serialize release and creation, including across service restarts. */
public final class MediaTekAudioService extends AudioService {
    private static final ExecutorService ROUTES = Executors.newSingleThreadExecutor();
    private final Handler mMain = new Handler(Looper.getMainLooper());
    private final Context mContext;
    private final AudioManager.OnAudioFocusChangeListener mFocus = change -> {
        if (change < 0 && isAudioActive()) {
            notifyDisconnectStopRequested();
        }
    };
    private volatile boolean mActive;
    private volatile AudioOutput mTarget;
    // Accessed only by ROUTES.
    private Process mPatch;

    public MediaTekAudioService(Context context) {
        super(context);
        mContext = context.getApplicationContext();
    }

    @Override
    public void startAudio() {
        if (mActive) {
            return;
        }
        mActive = true;
        if (mAudioManager.requestAudioFocus(mFocus, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN)
                != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            fail("focus denied");
            return;
        }
        registerAudioDeviceCallback();
        final AudioOutput output = resolvePlaybackStartOutput();
        applyAudioOutput(output, null);
        notifyOutputChanged(output);
        pulsePlaybackActivity();
    }

    @Override
    public void stopAudio() {
        mActive = false;
        mTarget = null;
        ROUTES.execute(this::release);
        unregisterAudioDeviceCallback();
        stopPlaybackActivityKeeper();
        mAudioManager.abandonAudioFocus(mFocus);
    }

    @Override
    protected boolean isAudioActive() {
        return mActive;
    }

    @Override
    protected boolean applyAudioOutput(AudioOutput output, AudioOutput previous) {
        if (output == AudioOutput.BLUETOOTH || !mActive) {
            return false;
        }
        mTarget = output;
        ROUTES.execute(() -> {
            if (mTarget != output) {
                return;
            }
            if (!release()) {
                fail("could not release previous patch");
                return;
            }
            if (mTarget == output) {
                open(output);
            }
        });
        return true;
    }

    private void open(AudioOutput output) {
        // Only the installed APK supplies code. No writable dex or user-provided arguments.
        final String apk = mContext.getApplicationInfo().sourceDir.replace("'", "'\\''");
        final String command = "CLASSPATH='" + apk + "' exec /system/bin/app_process / "
                + MediaTekPatch.class.getName() + " " + output.name();
        try {
            final Process child = new ProcessBuilder("su", "-c", command).redirectErrorStream(true).start();
            mPatch = child;
            final Runnable timeout = child::destroy;
            mMain.postDelayed(timeout, 5000);
            try {
                final BufferedReader reader = new BufferedReader(new InputStreamReader(child.getInputStream()));
                String line;
                while ((line = reader.readLine()) != null) {
                    if ("FM_PATCH_READY".equals(line)) {
                        Log.i(TAG, "MediaTek AudioPatch active " + output);
                        return;
                    }
                    if (line.startsWith("FM_PATCH_ERROR ")) {
                        Log.e(TAG, line);
                    }
                }
                throw new IOException("helper exited before creating patch");
            } finally {
                mMain.removeCallbacks(timeout);
            }
        } catch (IOException | RuntimeException e) {
            release();
            if (mTarget == output) {
                fail(e.toString());
            }
        }
    }

    private boolean release() {
        final Process child = mPatch;
        if (child == null) {
            return true;
        }
        mPatch = null;
        final Runnable timeout = child::destroy;
        mMain.postDelayed(timeout, 2000);
        try {
            child.getOutputStream().close();
            final int status = child.waitFor();
            Log.i(TAG, "MediaTek AudioPatch release exit=" + status);
            return status == 0;
        } catch (IOException | InterruptedException e) {
            Log.e(TAG, "MediaTek AudioPatch release failed", e);
            child.destroy();
            return false;
        } finally {
            mMain.removeCallbacks(timeout);
        }
    }

    private void fail(String reason) {
        Log.e(TAG, "MediaTek audio failed: " + reason);
        mMain.post(() -> {
            if (mActive) {
                Toast.makeText(mContext, R.string.mediatek_audio_failed, Toast.LENGTH_LONG).show();
                notifyDisconnectStopRequested();
            }
        });
    }
}
