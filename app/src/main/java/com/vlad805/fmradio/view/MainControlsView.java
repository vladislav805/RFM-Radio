package com.vlad805.fmradio.view;

import android.animation.ArgbEvaluator;
import android.animation.ObjectAnimator;
import android.animation.PropertyValuesHolder;
import android.animation.ValueAnimator;
import android.content.Context;
import android.content.res.ColorStateList;
import android.os.Handler;
import android.os.Looper;
import android.transition.ChangeBounds;
import android.transition.TransitionManager;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.AccelerateDecelerateInterpolator;
import android.widget.ImageView;
import android.widget.TextView;

import androidx.annotation.IdRes;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;
import androidx.interpolator.view.animation.FastOutSlowInInterpolator;

import com.google.android.material.button.MaterialButton;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.progressindicator.CircularProgressIndicator;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.service.audio.AudioOutput;

import java.util.HashMap;
import java.util.Locale;
import java.util.Map;

import static com.vlad805.fmradio.Utils.getTimeStringBySeconds;

/**
 * UI binder for the main screen's transport deck, power button progress, signal bars,
 * audio output button, and animated Material 3 status pills (STEREO/MONO, AF, REC).
 */
public final class MainControlsView {
    private static final long SEEK_PROGRESS_TIMEOUT_MS = 4000L;
    private static final long RECORD_TICK_INTERVAL_MS = 500L;

    private final View mRoot;
    private final Context mContext;
    private final Handler mUiHandler = new Handler(Looper.getMainLooper());

    private final MaterialButton mCtlToggle;
    private final CircularProgressIndicator mCtlToggleProgress;
    private final MaterialCardView mViewStereoModeCard;
    private final TextView mViewStereoMode;
    private final MaterialCardView mAfBadgeCard;
    private final TextView mAfBadge;
    private final SignalStrengthView mSignalStrength;
    private final MaterialCardView mBtnRecord;
    private final ImageView mRecordDot;
    private final TextView mRecordDuration;
    private final MaterialButton mBtnAudioOutput;

    private final Map<View, ValueAnimator> mPillAnimators = new HashMap<>();
    @Nullable
    private ObjectAnimator mRecordPulseAnimator;
    @Nullable
    private ValueAnimator mPowerColorAnimator;
    @Nullable
    private Boolean mLastPowerPlaying;
    @Nullable
    private Boolean mLastStereoState;
    @Nullable
    private Integer mLastAfCount;
    @Nullable
    private Boolean mLastRecordingState;
    @Nullable
    private RadioState mLastState;
    private boolean mRecordTickerRunning = false;
    private boolean mPowerSeeking = false;

    private final Runnable mClearPowerSeeking = () -> {
        if (mPowerSeeking) {
            mPowerSeeking = false;
            updatePowerButtonProgress(mLastState != null ? mLastState.getStatus() : TunerStatus.IDLE);
        }
    };

    private final Runnable mRecordTicker = new Runnable() {
        @Override
        public void run() {
            if (mLastState == null || !mLastState.isRecording()) {
                mRecordTickerRunning = false;
                return;
            }

            final long durationSec = Math.max(0L, mLastState.getRecordingDuration());

            if (mRecordDuration != null) {
                mRecordDuration.setText(getTimeStringBySeconds(durationSec));
            }

            mUiHandler.postDelayed(this, RECORD_TICK_INTERVAL_MS);
        }
    };

    public MainControlsView(@NonNull final View root, @NonNull final View.OnClickListener clickListener) {
        mRoot = root;
        mContext = root.getContext();

        mCtlToggle = root.findViewById(R.id.ctl_toggle);
        mCtlToggleProgress = root.findViewById(R.id.ctl_toggle_progress);
        mViewStereoModeCard = root.findViewById(R.id.stereo_mono_card);
        mViewStereoMode = root.findViewById(R.id.stereo_mono);

        final TunerDriver driver = TunerDriverDetector.getTunerDriver(mContext);

        if (driver.hasKnownCapabilities() && !driver.supportsStereoDetection() && mViewStereoModeCard != null) {
            mViewStereoModeCard.setVisibility(View.GONE);
        }

        mAfBadgeCard = root.findViewById(R.id.af_badge_card);
        mAfBadge = root.findViewById(R.id.af_badge);

        if (mAfBadgeCard != null) {
            mAfBadgeCard.setVisibility(View.VISIBLE);
        }

        mSignalStrength = root.findViewById(R.id.signal_strength);
        mBtnRecord = root.findViewById(R.id.btn_record);
        if (mBtnRecord != null && !driver.supportsPcmCapture()) {
            mBtnRecord.setVisibility(View.GONE);
        }
        mRecordDot = root.findViewById(R.id.record_dot);
        mRecordDuration = root.findViewById(R.id.record_duration_text);
        mBtnAudioOutput = root.findViewById(R.id.btn_audio_output);

        final int[] clickableIds = {
                R.id.ctl_toggle,
                R.id.ctl_go_down,
                R.id.ctl_go_up,
                R.id.ctl_seek_down,
                R.id.ctl_seek_up,
                R.id.btn_record,
                R.id.btn_audio_output,
                R.id.btn_settings_menu,
                R.id.af_badge_card,
                R.id.signal_strength
        };

        for (final int id : clickableIds) {
            final View view = root.findViewById(id);

            if (view != null) {
                view.setOnClickListener(clickListener);
            }
        }

        updateAfUi(null);
        updateStereoUi(false);
        updateAudioOutputUi(AudioOutput.HEADPHONES);
    }

    public void setLastState(@Nullable final RadioState state) {
        mLastState = state;
    }

    public void updateSignalMetrics(final int rmssi, final int sinr) {
        if (mSignalStrength == null) {
            return;
        }

        final boolean available = rmssi != RadioState.RMSSI_UNKNOWN || sinr != RadioState.SINR_UNKNOWN;

        if (available) {
            mSignalStrength.setMetrics(rmssi, sinr);
        } else {
            mSignalStrength.clear();
        }
    }

    public void updateAudioOutputUi(@NonNull final AudioOutput output) {
        if (mBtnAudioOutput == null) {
            return;
        }

        final int iconRes;
        final int descRes;

        switch (output) {
            case SPEAKER: {
                iconRes = R.drawable.ic_speaker;
                descRes = R.string.menu_output_speaker;
                break;
            }

            case BLUETOOTH: {
                iconRes = R.drawable.ic_bluetooth;
                descRes = R.string.menu_output_bluetooth;
                break;
            }

            case HEADPHONES:
            default: {
                iconRes = R.drawable.ic_headphones;
                descRes = R.string.menu_output_headphones;
                break;
            }
        }

        mBtnAudioOutput.setIconResource(iconRes);
        mBtnAudioOutput.setContentDescription(mContext.getString(descRes));
    }

    public void updateStereoUi(final boolean isStereo) {
        if (mViewStereoMode == null || mViewStereoModeCard == null) {
            return;
        }

        final TunerDriver driver = TunerDriverDetector.getTunerDriver(mContext);

        if (driver.hasKnownCapabilities() && !driver.supportsStereoDetection()) {
            mViewStereoModeCard.setVisibility(View.GONE);
            return;
        }

        mViewStereoModeCard.setVisibility(View.VISIBLE);
        mViewStereoMode.setContentDescription(mContext.getString(
                isStereo ? R.string.stereo_mode_active : R.string.mono_mode_active
        ));

        final boolean animate = mLastStereoState != null && mLastStereoState != isStereo;
        mLastStereoState = isStereo;

        final int bgColor = MaterialColors.getColor(
                mViewStereoModeCard,
                isStereo ? com.google.android.material.R.attr.colorSecondaryContainer : com.google.android.material.R.attr.colorSurfaceContainerHigh,
                ContextCompat.getColor(mContext, R.color.rfm_md_secondary_container)
        );
        final int strokeColor = MaterialColors.getColor(
                mViewStereoModeCard,
                isStereo ? com.google.android.material.R.attr.colorSecondary : com.google.android.material.R.attr.colorOutlineVariant,
                ContextCompat.getColor(mContext, R.color.rfm_md_secondary)
        );
        final int fgColor = MaterialColors.getColor(
                mViewStereoMode,
                isStereo ? com.google.android.material.R.attr.colorOnSecondaryContainer : com.google.android.material.R.attr.colorOnSurfaceVariant,
                ContextCompat.getColor(mContext, R.color.rfm_md_on_secondary_container)
        );

        applyPillStyle(
                mViewStereoModeCard,
                mViewStereoMode,
                mContext.getString(isStereo ? R.string.stereo_mode_label : R.string.mono_mode_label),
                bgColor,
                strokeColor,
                fgColor,
                animate
        );
    }

    public void updateAfUi(@Nullable final int[] af) {
        if (mAfBadge == null || mAfBadgeCard == null) {
            return;
        }

        final int count = af != null ? af.length : 0;
        final boolean hasAf = count > 0;
        final boolean animate = mLastAfCount != null && mLastAfCount != count;
        mLastAfCount = count;

        final String label = hasAf
                ? String.format(Locale.US, mContext.getString(R.string.rds_af_count), count)
                : mContext.getString(R.string.rds_af_label);
        final int bgColor = MaterialColors.getColor(
                mAfBadgeCard,
                hasAf ? com.google.android.material.R.attr.colorPrimaryContainer : com.google.android.material.R.attr.colorSurfaceContainerHigh,
                ContextCompat.getColor(mContext, hasAf ? R.color.rfm_md_primary_container : R.color.rfm_md_secondary_container)
        );
        final int strokeColor = MaterialColors.getColor(
                mAfBadgeCard,
                hasAf ? androidx.appcompat.R.attr.colorPrimary : com.google.android.material.R.attr.colorOutlineVariant,
                ContextCompat.getColor(mContext, hasAf ? R.color.rfm_md_primary : R.color.rfm_md_secondary_container)
        );
        final int fgColor = MaterialColors.getColor(
                mAfBadge,
                hasAf ? com.google.android.material.R.attr.colorOnPrimaryContainer : com.google.android.material.R.attr.colorOnSurfaceVariant,
                ContextCompat.getColor(mContext, hasAf ? R.color.rfm_md_on_primary_container : R.color.text_secondary)
        );

        applyPillStyle(mAfBadgeCard, mAfBadge, label, bgColor, strokeColor, fgColor, animate);
    }

    public void updateRecordingUi(@NonNull final RadioState state) {
        if (mBtnRecord == null || mRecordDuration == null) {
            return;
        }

        final boolean isRecording = state.isRecording();
        final boolean animate = mLastRecordingState != null && mLastRecordingState != isRecording;
        mLastRecordingState = isRecording;

        final int bgColor = MaterialColors.getColor(
                mBtnRecord,
                isRecording ? com.google.android.material.R.attr.colorErrorContainer : com.google.android.material.R.attr.colorSurfaceContainerHigh,
                ContextCompat.getColor(mContext, isRecording ? R.color.rfm_md_error_container : R.color.rfm_md_secondary_container)
        );
        final int strokeColor = MaterialColors.getColor(
                mBtnRecord,
                isRecording ? androidx.appcompat.R.attr.colorError : com.google.android.material.R.attr.colorOutlineVariant,
                ContextCompat.getColor(mContext, isRecording ? R.color.rfm_record : R.color.rfm_md_secondary_container)
        );
        final int fgColor = MaterialColors.getColor(
                mRecordDuration,
                isRecording ? com.google.android.material.R.attr.colorOnErrorContainer : com.google.android.material.R.attr.colorOnSurface,
                ContextCompat.getColor(mContext, isRecording ? R.color.rfm_md_on_error_container : R.color.text_primary)
        );

        final String nextText = isRecording
                ? getTimeStringBySeconds(Math.max(0L, state.getRecordingDuration()))
                : mContext.getString(R.string.record_badge_idle);

        applyPillStyle(mBtnRecord, mRecordDuration, nextText, bgColor, strokeColor, fgColor, animate);

        if (isRecording) {
            startRecordPulseAnimation();

            if (!mRecordTickerRunning) {
                mRecordTickerRunning = true;
                mUiHandler.post(mRecordTicker);
            }
        } else {
            mUiHandler.removeCallbacks(mRecordTicker);
            mRecordTickerRunning = false;
            stopRecordPulseAnimation();
        }
    }

    public void beginPowerSeekProgress() {
        mPowerSeeking = true;
        mUiHandler.removeCallbacks(mClearPowerSeeking);
        mUiHandler.postDelayed(mClearPowerSeeking, SEEK_PROGRESS_TIMEOUT_MS);
        updatePowerButtonProgress(mLastState != null ? mLastState.getStatus() : TunerStatus.ENABLED);
    }

    public void clearPowerSeekProgress() {
        if (!mPowerSeeking) {
            return;
        }

        mPowerSeeking = false;
        mUiHandler.removeCallbacks(mClearPowerSeeking);
        updatePowerButtonProgress(mLastState != null ? mLastState.getStatus() : TunerStatus.IDLE);
    }

    public void resetPowerSeekingIfNotEnabled(@NonNull final TunerStatus status) {
        if (status != TunerStatus.ENABLED) {
            mPowerSeeking = false;
            mUiHandler.removeCallbacks(mClearPowerSeeking);
        }
    }

    public void updatePowerButtonProgress(@NonNull final TunerStatus status) {
        final boolean transitioning = isTransitioningStatus(status);
        final boolean busy = transitioning || mPowerSeeking;
        final boolean enabled = status == TunerStatus.IDLE || status == TunerStatus.ENABLED;

        if (mCtlToggleProgress != null) {
            mCtlToggleProgress.setVisibility(busy ? View.VISIBLE : View.GONE);

            if (busy) {
                mCtlToggleProgress.bringToFront();
            }
        }

        if (busy) {
            mCtlToggle.setIcon(null);
        } else {
            mCtlToggle.setIconResource(R.drawable.ic_rfm_power);
        }

        mCtlToggle.setEnabled(enabled && !busy);
        mCtlToggle.setAlpha((enabled || busy) ? 1f : .45f);
    }

    public void setEnabledToggleButton(final boolean enabled) {
        final TunerStatus status = mLastState != null ? mLastState.getStatus() : TunerStatus.IDLE;
        final boolean busy = isTransitioningStatus(status) || mPowerSeeking;
        mCtlToggle.setEnabled(enabled && !busy);
        mCtlToggle.setAlpha((enabled || busy) ? 1f : .45f);
    }

    public void setPlayingMainPlayButton(final boolean isPlay) {
        final int targetBg = MaterialColors.getColor(
                mCtlToggle,
                isPlay ? androidx.appcompat.R.attr.colorPrimary : com.google.android.material.R.attr.colorSurfaceContainerHighest,
                ContextCompat.getColor(mContext, isPlay ? R.color.rfm_md_primary : R.color.rfm_md_secondary_container)
        );
        final int targetFg = MaterialColors.getColor(
                mCtlToggle,
                isPlay ? com.google.android.material.R.attr.colorOnPrimary : androidx.appcompat.R.attr.colorPrimary,
                ContextCompat.getColor(mContext, isPlay ? R.color.rfm_md_on_primary : R.color.rfm_md_primary)
        );

        if (mCtlToggleProgress != null) {
            mCtlToggleProgress.setIndicatorColor(targetFg);
        }

        if (mLastPowerPlaying == null || mLastPowerPlaying == isPlay || !mCtlToggle.isLaidOut()) {
            mLastPowerPlaying = isPlay;
            mCtlToggle.setBackgroundTintList(ColorStateList.valueOf(targetBg));
            mCtlToggle.setIconTint(ColorStateList.valueOf(targetFg));
            return;
        }

        mLastPowerPlaying = isPlay;

        if (mPowerColorAnimator != null) {
            mPowerColorAnimator.cancel();
        }

        final ColorStateList currentBgTint = mCtlToggle.getBackgroundTintList();
        final ColorStateList currentFgTint = mCtlToggle.getIconTint();
        final int startBg = currentBgTint != null ? currentBgTint.getDefaultColor() : targetBg;
        final int startFg = currentFgTint != null ? currentFgTint.getDefaultColor() : targetFg;
        final ArgbEvaluator evaluator = new ArgbEvaluator();

        mPowerColorAnimator = ValueAnimator.ofFloat(0f, 1f);
        mPowerColorAnimator.setDuration(220L);
        mPowerColorAnimator.setInterpolator(new AccelerateDecelerateInterpolator());
        mPowerColorAnimator.addUpdateListener(animation -> {
            final float fraction = (float) animation.getAnimatedValue();
            mCtlToggle.setBackgroundTintList(ColorStateList.valueOf((int) evaluator.evaluate(fraction, startBg, targetBg)));
            mCtlToggle.setIconTint(ColorStateList.valueOf((int) evaluator.evaluate(fraction, startFg, targetFg)));
        });
        mPowerColorAnimator.start();
    }

    public void setEnabledUi(final boolean state) {
        final @IdRes int[] ids = {
                R.id.frequency_mhz,
                R.id.frequency_ps,
                R.id.frequency_pi,
                R.id.frequency_rt,
                R.id.frequency_pty,
                R.id.frequency_seek,
                R.id.stereo_mono_card,
                R.id.af_badge_card,
                R.id.signal_strength,
                R.id.btn_record,
                R.id.btn_audio_output,
                R.id.favorite_list
        };

        final float targetAlpha = state ? 1f : .45f;

        for (final int id : ids) {
            final View v = mRoot.findViewById(id);

            if (v != null) {
                v.setEnabled(state);
                v.animate().cancel();

                if (v.isLaidOut()) {
                    v.animate().alpha(targetAlpha).setDuration(200L).start();
                } else {
                    v.setAlpha(targetAlpha);
                }
            }
        }

        setTransportButtonsVisible(state);
    }

    public void release() {
        mUiHandler.removeCallbacks(mRecordTicker);
        mUiHandler.removeCallbacks(mClearPowerSeeking);
        mRecordTickerRunning = false;
        stopRecordPulseAnimation();

        if (mPowerColorAnimator != null) {
            mPowerColorAnimator.cancel();
            mPowerColorAnimator = null;
        }

        for (final ValueAnimator animator : mPillAnimators.values()) {
            animator.cancel();
        }

        mPillAnimators.clear();
    }

    private static boolean isTransitioningStatus(@NonNull final TunerStatus status) {
        return (
                status == TunerStatus.INSTALLING ||
                status == TunerStatus.INSTALLED ||
                status == TunerStatus.LAUNCHING ||
                status == TunerStatus.LAUNCHED ||
                status == TunerStatus.ENABLING ||
                status == TunerStatus.DISABLING
        );
    }

    private void applyPillStyle(
            @NonNull final MaterialCardView card,
            @NonNull final TextView labelView,
            @NonNull final String nextText,
            final int targetBg,
            final int targetStroke,
            final int targetFg,
            final boolean animate
    ) {
        final ValueAnimator prevAnimator = mPillAnimators.remove(card);

        if (prevAnimator != null) {
            prevAnimator.cancel();
        }

        if (!animate || !card.isLaidOut()) {
            labelView.setText(nextText);
            card.setCardBackgroundColor(targetBg);
            card.setStrokeColor(targetStroke);
            labelView.setTextColor(targetFg);
            return;
        }

        if (card.getParent() instanceof ViewGroup) {
            final ChangeBounds bounds = new ChangeBounds();
            bounds.setDuration(220L);
            bounds.setInterpolator(new FastOutSlowInInterpolator());
            bounds.addTarget(card);
            bounds.addTarget(labelView);

            if (card.getChildCount() > 0) {
                final View child = card.getChildAt(0);
                bounds.addTarget(child);

                if (child instanceof ViewGroup) {
                    final ViewGroup group = (ViewGroup) child;

                    for (int i = 0; i < group.getChildCount(); i++) {
                        bounds.addTarget(group.getChildAt(i));
                    }
                }
            }

            TransitionManager.beginDelayedTransition((ViewGroup) card.getParent(), bounds);
        }

        final boolean textChanged = !nextText.contentEquals(labelView.getText());
        labelView.setText(nextText);

        if (textChanged) {
            labelView.animate().cancel();
            labelView.setAlpha(0.35f);
            labelView.animate()
                    .alpha(1f)
                    .setDuration(180L)
                    .start();
        }

        final ColorStateList bgList = card.getCardBackgroundColor();
        final int startBg = bgList != null ? bgList.getDefaultColor() : targetBg;
        final int startStroke = card.getStrokeColor();
        final int startFg = labelView.getCurrentTextColor();
        final ArgbEvaluator evaluator = new ArgbEvaluator();

        final ValueAnimator colorAnim = ValueAnimator.ofFloat(0f, 1f);
        colorAnim.setDuration(220L);
        colorAnim.setInterpolator(new FastOutSlowInInterpolator());
        colorAnim.addUpdateListener(animation -> {
            final float f = (float) animation.getAnimatedValue();
            card.setCardBackgroundColor((int) evaluator.evaluate(f, startBg, targetBg));
            card.setStrokeColor((int) evaluator.evaluate(f, startStroke, targetStroke));
            labelView.setTextColor((int) evaluator.evaluate(f, startFg, targetFg));
        });
        mPillAnimators.put(card, colorAnim);
        colorAnim.start();
    }

    private void setTransportButtonsVisible(final boolean visible) {
        final View deck = mRoot.findViewById(R.id.transport_deck);
        final View seekDown = mRoot.findViewById(R.id.ctl_seek_down);
        final View goDown = mRoot.findViewById(R.id.ctl_go_down);
        final View goUp = mRoot.findViewById(R.id.ctl_go_up);
        final View seekUp = mRoot.findViewById(R.id.ctl_seek_up);

        if (deck == null || seekDown == null || goDown == null || goUp == null || seekUp == null) {
            return;
        }

        final FastOutSlowInInterpolator interpolator = new FastOutSlowInInterpolator();
        mCtlToggle.bringToFront();

        final View[] buttons = {goDown, seekDown, goUp, seekUp};
        final float toggleCenterX = mCtlToggle.getLeft() + mCtlToggle.getWidth() * 0.5f;

        if (visible) {
            if (seekDown.getVisibility() == View.VISIBLE && seekDown.getAlpha() == 1f) {
                return;
            }

            final long[] delays = {0L, 45L, 0L, 45L};

            for (final View btn : buttons) {
                btn.animate().cancel();
                btn.setClickable(true);
                btn.setEnabled(true);
                btn.setVisibility(View.VISIBLE);

                if (deck.isLaidOut()) {
                    btn.setAlpha(0f);
                } else {
                    btn.setAlpha(1f);
                    btn.setScaleX(1f);
                    btn.setScaleY(1f);
                    btn.setTranslationX(0f);
                }
            }

            if (deck.isLaidOut()) {
                deck.post(() -> {
                    final float center = mCtlToggle.getLeft() + mCtlToggle.getWidth() * 0.5f;
                    mCtlToggle.bringToFront();

                    for (int i = 0; i < buttons.length; i++) {
                        final View btn = buttons[i];
                        final float startX = center - (btn.getLeft() + btn.getWidth() * 0.5f);
                        btn.setAlpha(0f);
                        btn.setScaleX(0.68f);
                        btn.setScaleY(0.68f);
                        btn.setTranslationX(startX);
                        btn.animate()
                                .translationX(0f)
                                .alpha(1f)
                                .scaleX(1f)
                                .scaleY(1f)
                                .setStartDelay(delays[i])
                                .setDuration(280L)
                                .setInterpolator(interpolator)
                                .withEndAction(null)
                                .start();
                    }
                });
            }
        } else {
            if (seekDown.getVisibility() == View.GONE) {
                return;
            }

            final float density = mContext.getResources().getDisplayMetrics().density;
            final float[] fallbackOffsets = {56f * density, 112f * density, -56f * density, -112f * density};

            for (int i = 0; i < buttons.length; i++) {
                final View btn = buttons[i];
                btn.animate().cancel();
                btn.setClickable(false);

                if (deck.isLaidOut() && btn.getVisibility() == View.VISIBLE) {
                    final float endX = btn.getWidth() > 0
                            ? toggleCenterX - (btn.getLeft() + btn.getWidth() * 0.5f)
                            : fallbackOffsets[i];
                    btn.animate()
                            .translationX(endX)
                            .scaleX(0.55f)
                            .scaleY(0.55f)
                            .alpha(0.15f)
                            .setStartDelay(0L)
                            .setDuration(260L)
                            .setInterpolator(interpolator)
                            .withEndAction(() -> {
                                btn.setEnabled(false);
                                btn.setClickable(true);
                                btn.setVisibility(View.GONE);
                                btn.setTranslationX(0f);
                                btn.setScaleX(1f);
                                btn.setScaleY(1f);
                                btn.setAlpha(1f);
                            })
                            .start();
                } else {
                    btn.setEnabled(false);
                    btn.setClickable(true);
                    btn.setVisibility(View.GONE);
                }
            }
        }
    }

    private void startRecordPulseAnimation() {
        if (mRecordDot == null || (mRecordPulseAnimator != null && mRecordPulseAnimator.isRunning())) {
            return;
        }

        mRecordPulseAnimator = ObjectAnimator.ofPropertyValuesHolder(
                mRecordDot,
                PropertyValuesHolder.ofFloat(View.ALPHA, 0.28f, 1.0f),
                PropertyValuesHolder.ofFloat(View.SCALE_X, 0.85f, 1.18f),
                PropertyValuesHolder.ofFloat(View.SCALE_Y, 0.85f, 1.18f)
        );
        mRecordPulseAnimator.setDuration(700L);
        mRecordPulseAnimator.setRepeatMode(ValueAnimator.REVERSE);
        mRecordPulseAnimator.setRepeatCount(ValueAnimator.INFINITE);
        mRecordPulseAnimator.setInterpolator(new AccelerateDecelerateInterpolator());
        mRecordPulseAnimator.start();
    }

    private void stopRecordPulseAnimation() {
        if (mRecordPulseAnimator != null) {
            mRecordPulseAnimator.cancel();
            mRecordPulseAnimator = null;
        }

        if (mRecordDot != null) {
            mRecordDot.setAlpha(0.3f);
            mRecordDot.setScaleX(1f);
            mRecordDot.setScaleY(1f);
        }
    }
}
