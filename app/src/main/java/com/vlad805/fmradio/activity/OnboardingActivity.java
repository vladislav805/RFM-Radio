package com.vlad805.fmradio.activity;

import android.Manifest;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;

import androidx.annotation.DrawableRes;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.app.ActivityCompat;
import androidx.core.app.NotificationManagerCompat;
import androidx.core.content.ContextCompat;
import androidx.interpolator.view.animation.FastOutSlowInInterpolator;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.DynamicColors;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.progressindicator.CircularProgressIndicator;
import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.service.FMNotificationManager;
import com.vlad805.fmradio.service.audio.AudioSelection;
import com.vlad805.fmradio.service.fm.implementation.NativeTunerController;
import com.vlad805.fmradio.service.recording.RecordingStorage;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public class OnboardingActivity extends AppCompatActivity {
    private static final int TOTAL_STEPS = 3;
    private static final int STEP_ROOT = 0;
    private static final int STEP_DEVICE = 1;
    private static final int STEP_PERMISSIONS = 2;

    private static final int REQUEST_CODE_PERMISSIONS = 2101;
    private static final String STATE_STEP = "onboarding_step";
    private static final String STATE_PERMISSIONS_REQUESTED = "onboarding_permissions_requested";
    private static final String STATE_NOTIFICATIONS_REQUESTED = "onboarding_notifications_requested";
    private static final String[] ROOT_MANAGER_PACKAGES = {
            "com.topjohnwu.magisk",
            "me.weishu.kernelsu",
            "com.rifsxd.ksunext",
            "me.bmax.apatch"
    };

    private Storage mStorage;
    private ExecutorService mExecutor;

    private TextView mStepLabel;
    private LinearProgressIndicator mStepProgress;
    private MaterialCardView mCard;
    private MaterialCardView mIconContainer;
    private ImageView mIcon;
    private TextView mTitle;
    private TextView mDescription;

    private MaterialCardView mStatusCard;
    private CircularProgressIndicator mStatusProgress;
    private ImageView mStatusIcon;
    private TextView mStatusTitle;
    private TextView mStatusDetail;

    private View mPermissionsContainer;
    private ImageView mPermMicIcon;
    private TextView mPermMicBadge;
    private TextView mPermMicDesc;
    private View mPermStorageCard;
    private ImageView mPermStorageIcon;
    private TextView mPermStorageBadge;
    private TextView mPermStorageDesc;
    private View mPermNotificationsCard;
    private ImageView mPermNotificationsIcon;
    private TextView mPermNotificationsBadge;

    private MaterialButton mPrimaryButton;
    private MaterialButton mSecondaryButton;

    private int mCurrentStep = STEP_ROOT;
    private boolean mBusy = false;
    private boolean mPermissionsRequested = false;
    private boolean mNotificationsRequested = false;
    private boolean mPendingNotificationPrompt = false;

    @Nullable
    private NativeTunerController.ProbeResult mLastProbeResult;

    public static Intent createIntent(@NonNull final Context context) {
        return new Intent(context, OnboardingActivity.class);
    }

    @Override
    protected void onCreate(@Nullable final Bundle savedInstanceState) {
        DynamicColors.applyToActivityIfAvailable(this);
        super.onCreate(savedInstanceState);

        setContentView(R.layout.activity_onboarding);

        mStorage = Storage.get(this);
        mExecutor = Executors.newSingleThreadExecutor();

        bindViews();

        if (savedInstanceState != null) {
            mCurrentStep = savedInstanceState.getInt(STATE_STEP, STEP_ROOT);
            mPermissionsRequested = savedInstanceState.getBoolean(STATE_PERMISSIONS_REQUESTED, false);
            mNotificationsRequested = savedInstanceState.getBoolean(STATE_NOTIFICATIONS_REQUESTED, false);
        }

        showStep(mCurrentStep, false);
    }

    @Override
    protected void onResume() {
        super.onResume();

        if (mCurrentStep == STEP_PERMISSIONS) {
            updatePermissionsStepUi();
        }
    }

    @Override
    protected void onSaveInstanceState(@NonNull final Bundle outState) {
        super.onSaveInstanceState(outState);
        outState.putInt(STATE_STEP, mCurrentStep);
        outState.putBoolean(STATE_PERMISSIONS_REQUESTED, mPermissionsRequested);
        outState.putBoolean(STATE_NOTIFICATIONS_REQUESTED, mNotificationsRequested);
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();

        if (mExecutor != null) {
            mExecutor.shutdownNow();
            mExecutor = null;
        }
    }

    @Override
    public void onRequestPermissionsResult(
            final int requestCode,
            @NonNull final String[] permissions,
            @NonNull final int[] grantResults
    ) {
        if (requestCode == REQUEST_CODE_PERMISSIONS && mCurrentStep == STEP_PERMISSIONS) {
            if (mPendingNotificationPrompt) {
                mPendingNotificationPrompt = false;
                if (needsNotificationPermission() && !hasNotificationPermission() && !mNotificationsRequested) {
                    triggerNotificationPermissionPrompt();
                }
            }
            updatePermissionsStepUi();
        }

        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
    }

    private void bindViews() {
        mStepLabel = findViewById(R.id.onboarding_step_label);
        mStepProgress = findViewById(R.id.onboarding_step_progress);
        mCard = findViewById(R.id.onboarding_card);
        mIconContainer = findViewById(R.id.onboarding_icon_container);
        mIcon = findViewById(R.id.onboarding_icon);
        mTitle = findViewById(R.id.onboarding_title);
        mDescription = findViewById(R.id.onboarding_description);

        mStatusCard = findViewById(R.id.onboarding_status_card);
        mStatusProgress = findViewById(R.id.onboarding_status_progress);
        mStatusIcon = findViewById(R.id.onboarding_status_icon);
        mStatusTitle = findViewById(R.id.onboarding_status_title);
        mStatusDetail = findViewById(R.id.onboarding_status_detail);

        mPermissionsContainer = findViewById(R.id.onboarding_permissions_container);
        mPermMicIcon = findViewById(R.id.onboarding_perm_mic_icon);
        mPermMicBadge = findViewById(R.id.onboarding_perm_mic_badge);
        mPermMicDesc = findViewById(R.id.onboarding_perm_mic_desc);
        mPermStorageCard = findViewById(R.id.onboarding_perm_storage_card);
        mPermStorageIcon = findViewById(R.id.onboarding_perm_storage_icon);
        mPermStorageBadge = findViewById(R.id.onboarding_perm_storage_badge);
        mPermStorageDesc = findViewById(R.id.onboarding_perm_storage_desc);
        mPermNotificationsCard = findViewById(R.id.onboarding_perm_notifications_card);
        mPermNotificationsIcon = findViewById(R.id.onboarding_perm_notifications_icon);
        mPermNotificationsBadge = findViewById(R.id.onboarding_perm_notifications_badge);

        mPrimaryButton = findViewById(R.id.onboarding_primary_button);
        mSecondaryButton = findViewById(R.id.onboarding_secondary_button);
    }

    private void showStep(final int step, final boolean animate) {
        mCurrentStep = step;
        mBusy = false;

        mStepLabel.setText(getString(R.string.onboarding_step_indicator, step + 1, TOTAL_STEPS));
        mStepProgress.setProgressCompat(step + 1, animate);

        mStatusCard.setVisibility(View.GONE);
        mPermissionsContainer.setVisibility(View.GONE);
        mSecondaryButton.setVisibility(View.GONE);
        mPrimaryButton.setEnabled(true);
        mSecondaryButton.setEnabled(true);

        switch (step) {
            case STEP_ROOT: {
                setHeroIcon(R.drawable.ic_shield, false);
                mTitle.setText(R.string.onboarding_root_title);
                mDescription.setText(R.string.onboarding_root_desc);
                mPrimaryButton.setText(R.string.onboarding_root_action);
                mPrimaryButton.setOnClickListener(v -> requestRootCheck());
                break;
            }

            case STEP_DEVICE: {
                setHeroIcon(R.drawable.ic_tuner, false);
                mTitle.setText(R.string.onboarding_device_title);
                mDescription.setText(R.string.onboarding_device_desc);
                mPrimaryButton.setText(R.string.onboarding_action_continue);
                mPrimaryButton.setEnabled(false);

                if (mLastProbeResult != null && mLastProbeResult.getStatus() == NativeTunerController.ProbeResult.Status.OK) {
                    applyProbeResult(mLastProbeResult);
                } else {
                    runDeviceProbe();
                }
                break;
            }

            case STEP_PERMISSIONS: {
                setHeroIcon(R.drawable.ic_mic, false);
                mTitle.setText(R.string.onboarding_permissions_title);
                mPermissionsContainer.setVisibility(View.VISIBLE);
                updatePermissionsStepUi();
                break;
            }
        }

        if (animate) {
            animateCardTransition();
        }
    }

    private void animateCardTransition() {
        final float offset = 12f * getResources().getDisplayMetrics().density;
        mCard.animate().cancel();
        mCard.setAlpha(0f);
        mCard.setTranslationY(offset);
        mCard.animate()
                .alpha(1f)
                .translationY(0f)
                .setDuration(220L)
                .setInterpolator(new FastOutSlowInInterpolator())
                .start();
    }

    private void setHeroIcon(@DrawableRes final int iconRes, final boolean isError) {
        final int bgAttr = isError
                ? com.google.android.material.R.attr.colorErrorContainer
                : com.google.android.material.R.attr.colorPrimaryContainer;
        final int fgAttr = isError
                ? com.google.android.material.R.attr.colorOnErrorContainer
                : com.google.android.material.R.attr.colorOnPrimaryContainer;

        final int bgColor = MaterialColors.getColor(
                mIconContainer,
                bgAttr,
                ContextCompat.getColor(this, isError ? R.color.rfm_md_error_container : R.color.rfm_md_primary_container)
        );
        final int fgColor = MaterialColors.getColor(
                mIcon,
                fgAttr,
                ContextCompat.getColor(this, isError ? R.color.rfm_md_on_error_container : R.color.rfm_md_on_primary_container)
        );

        mIconContainer.setCardBackgroundColor(bgColor);
        mIcon.setImageResource(iconRes);
        mIcon.setImageTintList(ColorStateList.valueOf(fgColor));
    }

    private void showStatusLoading(@NonNull final String title, @NonNull final String detail) {
        final int bgColor = MaterialColors.getColor(
                mStatusCard,
                com.google.android.material.R.attr.colorSurfaceContainerHigh,
                ContextCompat.getColor(this, R.color.rfm_md_secondary_container)
        );
        final int titleColor = MaterialColors.getColor(
                mStatusTitle,
                com.google.android.material.R.attr.colorOnSurface,
                ContextCompat.getColor(this, R.color.text_primary)
        );
        final int detailColor = MaterialColors.getColor(
                mStatusDetail,
                com.google.android.material.R.attr.colorOnSurfaceVariant,
                ContextCompat.getColor(this, R.color.text_secondary)
        );

        mStatusCard.setCardBackgroundColor(bgColor);
        mStatusProgress.setVisibility(View.VISIBLE);
        mStatusIcon.setVisibility(View.INVISIBLE);
        mStatusTitle.setTextColor(titleColor);
        mStatusDetail.setTextColor(detailColor);
        mStatusTitle.setText(title);
        mStatusDetail.setText(detail);
        mStatusCard.setVisibility(View.VISIBLE);
    }

    private void showStatusResult(
            final boolean success,
            @NonNull final String title,
            @NonNull final String detail
    ) {
        final int bgColor = MaterialColors.getColor(
                mStatusCard,
                success
                        ? com.google.android.material.R.attr.colorPrimaryContainer
                        : com.google.android.material.R.attr.colorErrorContainer,
                ContextCompat.getColor(this, success ? R.color.rfm_md_primary_container : R.color.rfm_md_error_container)
        );
        final int fgColor = MaterialColors.getColor(
                mStatusTitle,
                success
                        ? com.google.android.material.R.attr.colorOnPrimaryContainer
                        : com.google.android.material.R.attr.colorOnErrorContainer,
                ContextCompat.getColor(this, success ? R.color.rfm_md_on_primary_container : R.color.rfm_md_on_error_container)
        );

        mStatusCard.setCardBackgroundColor(bgColor);
        mStatusProgress.setVisibility(View.GONE);
        mStatusIcon.setVisibility(View.VISIBLE);
        mStatusIcon.setImageResource(success ? R.drawable.ic_done : R.drawable.ic_info);
        mStatusIcon.setImageTintList(ColorStateList.valueOf(fgColor));
        mStatusTitle.setTextColor(fgColor);
        mStatusDetail.setTextColor(fgColor);
        mStatusTitle.setText(title);
        mStatusDetail.setText(detail);
        mStatusCard.setVisibility(View.VISIBLE);
    }

    private void requestRootCheck() {
        if (mBusy || mExecutor == null) {
            return;
        }

        mBusy = true;
        mPrimaryButton.setEnabled(false);
        mSecondaryButton.setVisibility(View.GONE);
        setHeroIcon(R.drawable.ic_shield, false);
        showStatusLoading(
                getString(R.string.onboarding_root_checking),
                getString(R.string.onboarding_root_checking_detail)
        );

        mExecutor.execute(() -> {
            final boolean suPresent = Utils.isRootEnvironmentAvailable();
            final boolean rootGranted = suPresent && Utils.requestRootAccess();

            runOnUiThread(() -> {
                if (isFinishing() || isDestroyed()) {
                    return;
                }

                mBusy = false;
                mPrimaryButton.setEnabled(true);

                if (!suPresent) {
                    setHeroIcon(R.drawable.ic_shield, true);
                    showStatusResult(
                            false,
                            getString(R.string.onboarding_root_missing_title),
                            getString(R.string.onboarding_root_missing_detail)
                    );
                    mPrimaryButton.setText(R.string.onboarding_action_retry);
                    return;
                }

                if (!rootGranted) {
                    setHeroIcon(R.drawable.ic_shield, true);
                    showStatusResult(
                            false,
                            getString(R.string.onboarding_root_denied_title),
                            getString(R.string.onboarding_root_denied_detail)
                    );
                    mPrimaryButton.setText(R.string.onboarding_action_retry);
                    showOpenRootManagerButtonIfAvailable();
                    return;
                }

                mLastProbeResult = null;
                showStep(STEP_DEVICE, true);
            });
        });
    }

    private void showOpenRootManagerButtonIfAvailable() {
        final PackageManager pm = getPackageManager();

        for (final String packageName : ROOT_MANAGER_PACKAGES) {
            final Intent launchIntent = pm.getLaunchIntentForPackage(packageName);
            if (launchIntent == null) {
                continue;
            }

            if ("com.topjohnwu.magisk".equals(packageName)) {
                launchIntent.putExtra("section", "superuser");
            }

            CharSequence appLabel = packageName;
            try {
                appLabel = pm.getApplicationLabel(pm.getApplicationInfo(packageName, 0));
            } catch (final PackageManager.NameNotFoundException ignored) {
            }

            mSecondaryButton.setVisibility(View.VISIBLE);
            mSecondaryButton.setText(getString(R.string.onboarding_action_open_root_manager, appLabel));
            mSecondaryButton.setOnClickListener(v -> startActivity(launchIntent));
            return;
        }

        mSecondaryButton.setVisibility(View.GONE);
    }

    private void runDeviceProbe() {
        if (mBusy || mExecutor == null) {
            return;
        }

        mBusy = true;
        mPrimaryButton.setEnabled(false);
        mSecondaryButton.setVisibility(View.GONE);
        setHeroIcon(R.drawable.ic_tuner, false);
        showStatusLoading(
                getString(R.string.onboarding_device_checking),
                getString(R.string.onboarding_device_checking_detail)
        );

        mExecutor.execute(() -> {
            final NativeTunerController.ProbeResult result = NativeTunerController.probeDevice(this);

            runOnUiThread(() -> {
                if (isFinishing() || isDestroyed()) {
                    return;
                }

                mBusy = false;
                mLastProbeResult = result;
                applyProbeResult(result);
            });
        });
    }

    private void applyProbeResult(@NonNull final NativeTunerController.ProbeResult result) {
        mPrimaryButton.setEnabled(true);

        switch (result.getStatus()) {
            case OK: {
                setHeroIcon(R.drawable.ic_tuner, false);
                final String backendName = getBackendDisplayName(result.getDriver());
                showStatusResult(
                        true,
                        getString(R.string.onboarding_device_supported_title),
                        getString(R.string.onboarding_device_supported_detail, backendName)
                );
                mSecondaryButton.setVisibility(View.GONE);
                mPrimaryButton.setText(R.string.onboarding_action_continue);
                mPrimaryButton.setOnClickListener(v -> showStep(STEP_PERMISSIONS, true));
                break;
            }

            case UNSUPPORTED: {
                setHeroIcon(R.drawable.ic_tuner, true);
                showStatusResult(
                        false,
                        getString(R.string.onboarding_device_unsupported_title),
                        getString(R.string.onboarding_device_unsupported_detail)
                );
                mPrimaryButton.setText(R.string.onboarding_action_retry);
                mPrimaryButton.setOnClickListener(v -> runDeviceProbe());
                mSecondaryButton.setVisibility(View.VISIBLE);
                mSecondaryButton.setText(R.string.onboarding_action_close);
                mSecondaryButton.setOnClickListener(v -> finish());
                break;
            }

            case ROOT_DENIED: {
                setHeroIcon(R.drawable.ic_tuner, true);
                showStatusResult(
                        false,
                        getString(R.string.onboarding_root_denied_title),
                        getString(R.string.onboarding_root_denied_detail)
                );
                mPrimaryButton.setText(R.string.onboarding_action_retry);
                mPrimaryButton.setOnClickListener(v -> runDeviceProbe());
                mSecondaryButton.setVisibility(View.VISIBLE);
                mSecondaryButton.setText(R.string.onboarding_action_back);
                mSecondaryButton.setOnClickListener(v -> showStep(STEP_ROOT, true));
                break;
            }

            case ERROR: {
                setHeroIcon(R.drawable.ic_tuner, true);
                final String detail = result.getErrorMessage() != null
                        ? result.getErrorMessage()
                        : getString(R.string.onboarding_device_unsupported_detail);
                showStatusResult(
                        false,
                        getString(R.string.onboarding_device_error_title),
                        detail
                );
                mPrimaryButton.setText(R.string.onboarding_action_retry);
                mPrimaryButton.setOnClickListener(v -> runDeviceProbe());
                mSecondaryButton.setVisibility(View.VISIBLE);
                mSecondaryButton.setText(R.string.onboarding_action_back);
                mSecondaryButton.setOnClickListener(v -> showStep(STEP_ROOT, true));
                break;
            }
        }
    }

    @NonNull
    private String getBackendDisplayName(@NonNull final TunerDriver driver) {
        switch (driver) {
            case V4L2_QCOM: {
                return getString(R.string.onboarding_backend_v4l2_qcom);
            }

            case V4L2_RTC6226: {
                return getString(R.string.onboarding_backend_v4l2_rtc6226);
            }

            case MEDIATEK:
                return getString(R.string.onboarding_backend_mediatek);
            case HCI_QCOM: {
                return getString(R.string.onboarding_backend_hci_qcom);
            }

            case V4L2_EXYNOS: {
                return getString(R.string.onboarding_backend_v4l2_exynos);
            }

            default: {
                return driver.name();
            }
        }
    }

    private void updatePermissionsStepUi() {
        final boolean micRequired = isMicRequiredForPlayback();
        final boolean legacyWriteStorage = RecordingStorage.requiresStoragePermission(this);
        final String storagePermission = getStoragePermission();
        final boolean needsNotifications = needsNotificationPermission();

        final boolean hasMic = hasPermission(Manifest.permission.RECORD_AUDIO);
        final boolean hasStorage = hasPermission(storagePermission);
        final boolean hasNotifications = !needsNotifications || hasNotificationPermission();

        mDescription.setText(
                micRequired
                        ? R.string.onboarding_permissions_desc_required
                        : R.string.onboarding_permissions_desc_optional
        );

        mPermMicDesc.setText(
                micRequired
                        ? R.string.onboarding_perm_mic_desc_required
                        : R.string.onboarding_perm_mic_desc_optional
        );

        updatePermissionRow(
                mPermMicIcon,
                R.drawable.ic_mic,
                mPermMicBadge,
                hasMic,
                micRequired ? R.string.onboarding_badge_required : R.string.onboarding_badge_optional
        );

        mPermStorageCard.setVisibility(View.VISIBLE);
        mPermStorageDesc.setText(
                legacyWriteStorage
                        ? R.string.onboarding_perm_storage_desc
                        : R.string.onboarding_perm_storage_desc_read
        );
        updatePermissionRow(
                mPermStorageIcon,
                R.drawable.ic_directory,
                mPermStorageBadge,
                hasStorage,
                R.string.onboarding_badge_optional
        );

        if (needsNotifications) {
            mPermNotificationsCard.setVisibility(View.VISIBLE);
            updatePermissionRow(
                    mPermNotificationsIcon,
                    R.drawable.ic_notifications,
                    mPermNotificationsBadge,
                    hasNotifications,
                    R.string.onboarding_badge_recommended
            );
        } else {
            mPermNotificationsCard.setVisibility(View.GONE);
        }

        final boolean capture = TunerDriverDetector.getTunerDriver(this).supportsPcmCapture();
        findViewById(R.id.onboarding_perm_mic_card).setVisibility(capture ? View.VISIBLE : View.GONE);
        mPermStorageCard.setVisibility(capture ? View.VISIBLE : View.GONE);
        if (!capture) {
            mDescription.setText(R.string.mediatek_playback);
        }
        final List<String> missingRuntime = getMissingRuntimePermissions(storagePermission);
        final boolean missingNotifications = needsNotifications && !hasNotifications;

        if (missingRuntime.isEmpty() && !missingNotifications) {
            mSecondaryButton.setVisibility(View.GONE);
            mPrimaryButton.setText(R.string.onboarding_action_finish);
            mPrimaryButton.setOnClickListener(v -> completeOnboarding());
            return;
        }

        final boolean canRequestRuntime = !missingRuntime.isEmpty() && !shouldOpenAppSettings(missingRuntime);
        final boolean canRequestNotifications = missingNotifications && !mNotificationsRequested;

        if (canRequestRuntime) {
            mPrimaryButton.setText(R.string.onboarding_action_grant_permissions);
            mPrimaryButton.setOnClickListener(v -> {
                mPermissionsRequested = true;
                mPendingNotificationPrompt = canRequestNotifications;
                ActivityCompat.requestPermissions(
                        this,
                        missingRuntime.toArray(new String[0]),
                        REQUEST_CODE_PERMISSIONS
                );
            });
        } else if (canRequestNotifications) {
            mPrimaryButton.setText(R.string.onboarding_action_grant_permissions);
            mPrimaryButton.setOnClickListener(v -> triggerNotificationPermissionPrompt());
        } else {
            mPrimaryButton.setText(R.string.onboarding_action_open_settings);
            mPrimaryButton.setOnClickListener(v -> {
                if (missingRuntime.isEmpty() && missingNotifications) {
                    openNotificationSettings();
                } else {
                    openAppSettings();
                }
            });
        }

        final boolean canSkip = !micRequired || hasMic;

        if (canSkip) {
            mSecondaryButton.setVisibility(View.VISIBLE);
            mSecondaryButton.setText(R.string.onboarding_action_skip);
            mSecondaryButton.setOnClickListener(v -> completeOnboarding());
        } else {
            mSecondaryButton.setVisibility(View.GONE);
        }
    }

    private void updatePermissionRow(
            @NonNull final ImageView iconView,
            @DrawableRes final int defaultIconRes,
            @NonNull final TextView badgeView,
            final boolean granted,
            final int pendingBadgeRes
    ) {
        final int colorAttr = granted
                ? androidx.appcompat.R.attr.colorPrimary
                : com.google.android.material.R.attr.colorOnSurfaceVariant;
        final int color = MaterialColors.getColor(
                badgeView,
                colorAttr,
                ContextCompat.getColor(this, granted ? R.color.rfm_md_primary : R.color.text_secondary)
        );

        iconView.setImageResource(granted ? R.drawable.ic_done : defaultIconRes);
        iconView.setImageTintList(ColorStateList.valueOf(color));
        badgeView.setText(granted ? R.string.onboarding_badge_granted : pendingBadgeRes);
        badgeView.setTextColor(color);
    }

    private boolean isMicRequiredForPlayback() {
        return AudioSelection.resolve(TunerDriverDetector.getTunerDriver(this)).path() == AudioSelection.Path.PCM_LOOPBACK;
    }

    private boolean hasPermission(@NonNull final String permission) {
        return ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED;
    }

    private boolean needsNotificationPermission() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU;
    }

    private boolean hasNotificationPermission() {
        return NotificationManagerCompat.from(this).areNotificationsEnabled();
    }

    private void triggerNotificationPermissionPrompt() {
        mNotificationsRequested = true;

        if (
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                getApplicationInfo().targetSdkVersion >= Build.VERSION_CODES.TIRAMISU
        ) {
            ActivityCompat.requestPermissions(
                    this,
                    new String[]{ Manifest.permission.POST_NOTIFICATIONS },
                    REQUEST_CODE_PERMISSIONS
            );
            return;
        }

        // For targetSdk < 33 on Android 13+, the system shows the notifications permission dialog
        // automatically when the app creates its first NotificationChannel.
        new FMNotificationManager(this).createChannels();
        updatePermissionsStepUi();
    }

    @NonNull
    private String getStoragePermission() {
        if (RecordingStorage.requiresStoragePermission(this)) {
            return Manifest.permission.WRITE_EXTERNAL_STORAGE;
        }

        if (
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                getApplicationInfo().targetSdkVersion >= Build.VERSION_CODES.TIRAMISU
        ) {
            return Manifest.permission.READ_MEDIA_AUDIO;
        }

        return Manifest.permission.READ_EXTERNAL_STORAGE;
    }

    @NonNull
    private List<String> getMissingRuntimePermissions(@NonNull final String storagePermission) {
        final List<String> missing = new ArrayList<>(2);
        if (!TunerDriverDetector.getTunerDriver(this).supportsPcmCapture()) {
            return missing;
        }

        if (!hasPermission(Manifest.permission.RECORD_AUDIO)) {
            missing.add(Manifest.permission.RECORD_AUDIO);
        }

        if (!hasPermission(storagePermission)) {
            missing.add(storagePermission);
        }

        return missing;
    }

    private boolean shouldOpenAppSettings(@NonNull final List<String> missing) {
        if (!mPermissionsRequested) {
            return false;
        }

        for (final String permission : missing) {
            if (!ActivityCompat.shouldShowRequestPermissionRationale(this, permission)) {
                return true;
            }
        }

        return false;
    }

    private void openAppSettings() {
        final Intent intent = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)
                .setData(Uri.fromParts("package", getPackageName(), null));
        startActivity(intent);
    }

    private void openNotificationSettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            final Intent intent = new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, getPackageName());
            startActivity(intent);
            return;
        }

        openAppSettings();
    }

    private void completeOnboarding() {
        mStorage.setOnboardingCompleted(true);

        final Intent intent = new Intent(this, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
        startActivity(intent);
        finish();
    }
}
