package com.vlad805.fmradio.helper;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;

import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.recording.RecordingStorage;

/**
 * Encapsulates runtime permission checks, requests, rationale-to-settings dialogs,
 * and result callbacks for recording and legacy FM audio playback.
 */
public final class RadioPermissionHelper {
    private static final int REQUEST_CODE_RECORD_PERMISSIONS = 1051;
    private static final int REQUEST_CODE_PLAYBACK_PERMISSION = 1052;
    private static final int REQUEST_CODE_BLUETOOTH_PERMISSION = 1053;

    private final Activity mActivity;
    private final Toast mToast;

    private boolean mRecordPermissionsRequested = false;
    private boolean mPlaybackPermissionRequested = false;
    private boolean mBluetoothPermissionRequested = false;
    @Nullable
    private Runnable mPendingRecordAction;
    @Nullable
    private Runnable mPendingPlaybackAction;
    @Nullable
    private Runnable mPendingBluetoothAction;

    public RadioPermissionHelper(@NonNull final Activity activity, @NonNull final Toast toast) {
        mActivity = activity;
        mToast = toast;
    }

    /**
     * Runs {@code onGranted} immediately when legacy playback permission is not required or
     * already granted; otherwise prompts the user and runs {@code onGranted} upon approval.
     */
    public void runWithPlaybackPermission(@NonNull final Runnable onGranted) {
        if (!needsPlaybackPermissionForLegacyAudio() || hasPlaybackPermission()) {
            onGranted.run();
            return;
        }

        if (shouldOpenPlaybackPermissionSettings()) {
            showPlaybackPermissionSettingsDialog();
            return;
        }

        mPendingPlaybackAction = onGranted;
        mPlaybackPermissionRequested = true;
        ActivityCompat.requestPermissions(
                mActivity,
                new String[]{Manifest.permission.RECORD_AUDIO},
                REQUEST_CODE_PLAYBACK_PERMISSION
        );
    }

    /**
     * Runs {@code onGranted} immediately when recording permissions are granted;
     * otherwise prompts the user and runs {@code onGranted} upon approval.
     */
    public void runWithRecordingPermissions(@NonNull final Runnable onGranted) {
        if (hasRecordingPermissions(mActivity)) {
            onGranted.run();
            return;
        }

        if (shouldOpenRecordingPermissionSettings()) {
            showRecordingPermissionSettingsDialog();
            return;
        }

        mPendingRecordAction = onGranted;
        mRecordPermissionsRequested = true;

        final String[] permissions = !RecordingStorage.requiresStoragePermission(mActivity)
                ? new String[]{Manifest.permission.RECORD_AUDIO}
                : new String[]{
                        Manifest.permission.RECORD_AUDIO,
                        Manifest.permission.WRITE_EXTERNAL_STORAGE
                };

        ActivityCompat.requestPermissions(mActivity, permissions, REQUEST_CODE_RECORD_PERMISSIONS);
    }

    /**
     * Runs {@code onGranted} immediately when {@code RECORD_AUDIO} is already granted;
     * otherwise prompts the user for Bluetooth PCM bridge capture permission.
     */
    public void runWithBluetoothOutputPermission(@NonNull final Runnable onGranted) {
        if (hasPlaybackPermission()) {
            onGranted.run();
            return;
        }

        if (shouldOpenBluetoothPermissionSettings()) {
            showBluetoothPermissionSettingsDialog();
            return;
        }

        mPendingBluetoothAction = onGranted;
        mBluetoothPermissionRequested = true;
        ActivityCompat.requestPermissions(
                mActivity,
                new String[]{Manifest.permission.RECORD_AUDIO},
                REQUEST_CODE_BLUETOOTH_PERMISSION
        );
    }

    public void onRequestPermissionsResult(final int requestCode) {
        if (requestCode == REQUEST_CODE_RECORD_PERMISSIONS) {
            final Runnable pending = mPendingRecordAction;
            mPendingRecordAction = null;

            if (pending == null) {
                return;
            }

            if (hasRecordingPermissions(mActivity)) {
                pending.run();
            } else {
                mToast.text(mActivity.getString(R.string.record_permission_denied)).show();
            }
        }

        if (requestCode == REQUEST_CODE_PLAYBACK_PERMISSION) {
            final Runnable pending = mPendingPlaybackAction;
            mPendingPlaybackAction = null;

            if (pending == null) {
                return;
            }

            if (hasPlaybackPermission()) {
                pending.run();
            } else {
                mToast.text(mActivity.getString(R.string.playback_permission_required)).show();
            }
        }

        if (requestCode == REQUEST_CODE_BLUETOOTH_PERMISSION) {
            final Runnable pending = mPendingBluetoothAction;
            mPendingBluetoothAction = null;

            if (pending == null) {
                return;
            }

            if (hasPlaybackPermission()) {
                pending.run();
            } else {
                mToast.text(mActivity.getString(R.string.bluetooth_permission_required)).show();
            }
        }
    }

    public static boolean hasRecordingPermissions(@NonNull final Context context) {
        final boolean hasRecordAudio =
                ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;

        if (!RecordingStorage.requiresStoragePermission(context)) {
            return hasRecordAudio;
        }

        return (
                hasRecordAudio &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
        );
    }

    private boolean hasPlaybackPermission() {
        return ContextCompat.checkSelfPermission(mActivity, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }

    private boolean needsPlaybackPermissionForLegacyAudio() {
        final TunerDriver driver = TunerDriverDetector.getTunerDriver();

        return (
                Build.VERSION.SDK_INT < Build.VERSION_CODES.O &&
                (driver == TunerDriver.V4L2_QCOM || driver == TunerDriver.V4L2_RTC6226)
        );
    }

    private boolean shouldOpenRecordingPermissionSettings() {
        if (!mRecordPermissionsRequested) {
            return false;
        }

        if (!RecordingStorage.requiresStoragePermission(mActivity)) {
            return !ActivityCompat.shouldShowRequestPermissionRationale(mActivity, Manifest.permission.RECORD_AUDIO);
        }

        return (
                !ActivityCompat.shouldShowRequestPermissionRationale(mActivity, Manifest.permission.RECORD_AUDIO) &&
                !ActivityCompat.shouldShowRequestPermissionRationale(mActivity, Manifest.permission.WRITE_EXTERNAL_STORAGE)
        );
    }

    private void showRecordingPermissionSettingsDialog() {
        new MaterialAlertDialogBuilder(mActivity)
                .setTitle(R.string.record_permissions_required_title)
                .setMessage(R.string.record_permissions_required)
                .setPositiveButton(R.string.record_permissions_open_settings, (DialogInterface dialog, int which) -> openAppSettings())
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private boolean shouldOpenPlaybackPermissionSettings() {
        if (!mPlaybackPermissionRequested) {
            return false;
        }

        return !ActivityCompat.shouldShowRequestPermissionRationale(mActivity, Manifest.permission.RECORD_AUDIO);
    }

    private void showPlaybackPermissionSettingsDialog() {
        new MaterialAlertDialogBuilder(mActivity)
                .setTitle(R.string.playback_permission_required_title)
                .setMessage(R.string.playback_permission_required)
                .setPositiveButton(R.string.record_permissions_open_settings, (DialogInterface dialog, int which) -> openAppSettings())
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private boolean shouldOpenBluetoothPermissionSettings() {
        if (!mBluetoothPermissionRequested) {
            return false;
        }

        return !ActivityCompat.shouldShowRequestPermissionRationale(mActivity, Manifest.permission.RECORD_AUDIO);
    }

    private void showBluetoothPermissionSettingsDialog() {
        new MaterialAlertDialogBuilder(mActivity)
                .setTitle(R.string.bluetooth_permission_required_title)
                .setMessage(R.string.bluetooth_permission_required)
                .setPositiveButton(R.string.record_permissions_open_settings, (DialogInterface dialog, int which) -> openAppSettings())
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void openAppSettings() {
        final Intent intent = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)
                .setData(Uri.fromParts("package", mActivity.getPackageName(), null));
        mActivity.startActivity(intent);
    }
}
