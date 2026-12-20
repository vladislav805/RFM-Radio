package com.vlad805.fmradio.view;

import android.content.Context;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import android.content.res.ColorStateList;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Handler;
import android.os.Looper;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;

import androidx.annotation.IdRes;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;

import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.service.audio.AudioOutput;
import com.vlad805.fmradio.service.audio.AudioOutputDevices;

import java.util.EnumMap;
import java.util.Map;

/**
 * Material 3 modal bottom sheet for switching audio output.
 */
public final class AudioOutputBottomSheet {
    public interface OnSelectListener {
        void onSelect(@NonNull AudioOutput output);
    }

    private static final long SWITCH_DISMISS_DELAY_MS = 90L;
    private static final float DISABLED_OPTION_ALPHA = 0.45f;

    private final Context mContext;
    @Nullable
    private final AudioManager mAudioManager;
    private final BottomSheetDialog mSheet;
    private final View mContent;
    @NonNull
    private AudioOutput mCurrent;
    private final OnSelectListener mListener;
    @Nullable
    private final Runnable mOnDismiss;
    private final Map<AudioOutput, OptionViews> mOptions = new EnumMap<>(AudioOutput.class);
    private final AudioDeviceCallback mDeviceCallback = new AudioDeviceCallback() {
        @Override
        public void onAudioDevicesAdded(final AudioDeviceInfo[] addedDevices) {
            refreshDeviceAvailability();
        }

        @Override
        public void onAudioDevicesRemoved(final AudioDeviceInfo[] removedDevices) {
            refreshDeviceAvailability();
        }
    };
    private boolean mDeviceCallbackRegistered = false;

    @NonNull
    public static AudioOutputBottomSheet show(
            @NonNull final Context context,
            @NonNull final AudioOutput current,
            @NonNull final OnSelectListener onSelect,
            @Nullable final Runnable onDismiss
    ) {
        final AudioOutputBottomSheet sheet = new AudioOutputBottomSheet(context, current, onSelect, onDismiss);
        sheet.show();

        return sheet;
    }

    private AudioOutputBottomSheet(
            @NonNull final Context context,
            @NonNull final AudioOutput current,
            @NonNull final OnSelectListener listener,
            @Nullable final Runnable onDismiss
    ) {
        mContext = context;
        mAudioManager = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
        mCurrent = current;
        mListener = listener;
        mOnDismiss = onDismiss;
        mSheet = new BottomSheetDialog(context);
        BottomSheetUtils.configureModalSheet(mSheet);

        mContent = LayoutInflater.from(context).inflate(R.layout.bottom_sheet_audio_output, null);
        mSheet.setContentView(mContent);

        bindOption(
                AudioOutput.HEADPHONES,
                R.id.audio_output_option_headphones,
                R.id.audio_output_headphones_icon,
                R.id.audio_output_headphones_label,
                R.id.audio_output_headphones_check
        );
        bindOption(
                AudioOutput.SPEAKER,
                R.id.audio_output_option_speaker,
                R.id.audio_output_speaker_icon,
                R.id.audio_output_speaker_label,
                R.id.audio_output_speaker_check
        );
        bindOption(
                AudioOutput.BLUETOOTH,
                R.id.audio_output_option_bluetooth,
                R.id.audio_output_bluetooth_icon,
                R.id.audio_output_bluetooth_label,
                R.id.audio_output_bluetooth_check
        );

        refreshDeviceAvailability();
        applySelection(current);

        mSheet.setOnDismissListener(dialog -> {
            unregisterDeviceCallback();

            if (mOnDismiss != null) {
                mOnDismiss.run();
            }
        });
    }

    public void updateCurrent(@NonNull final AudioOutput current) {
        mCurrent = current;
        refreshDeviceAvailability();
        applySelection(current);
    }

    public void dismiss() {
        if (mSheet.isShowing()) {
            mSheet.dismiss();
        }
    }

    private void show() {
        registerDeviceCallback();
        mSheet.show();
    }

    private void registerDeviceCallback() {
        if (mDeviceCallbackRegistered || mAudioManager == null) {
            return;
        }

        mAudioManager.registerAudioDeviceCallback(mDeviceCallback, new Handler(Looper.getMainLooper()));
        mDeviceCallbackRegistered = true;
    }

    private void unregisterDeviceCallback() {
        if (!mDeviceCallbackRegistered || mAudioManager == null) {
            return;
        }

        try {
            mAudioManager.unregisterAudioDeviceCallback(mDeviceCallback);
        } catch (final Throwable ignored) {
        }

        mDeviceCallbackRegistered = false;
    }

    private void refreshDeviceAvailability() {
        final boolean hasWiredHeadphones = AudioOutputDevices.hasWiredHeadphones(mAudioManager);
        final AudioDeviceInfo btDevice = AudioOutputDevices.findBluetoothOutputDevice(mAudioManager);

        final OptionViews headphones = mOptions.get(AudioOutput.HEADPHONES);

        if (headphones != null) {
            final boolean enabled = hasWiredHeadphones || mCurrent == AudioOutput.HEADPHONES;
            headphones.card.setEnabled(enabled);
            headphones.card.setClickable(enabled);
            headphones.card.setAlpha(enabled ? 1f : DISABLED_OPTION_ALPHA);
        }

        final OptionViews bluetooth = mOptions.get(AudioOutput.BLUETOOTH);

        if (bluetooth != null) {
            final boolean visible = TunerDriverDetector.getTunerDriver(mContext).supportsPcmCapture()
                    && (btDevice != null || mCurrent == AudioOutput.BLUETOOTH);
            bluetooth.card.setVisibility(visible ? View.VISIBLE : View.GONE);

            if (btDevice != null) {
                final CharSequence btName = btDevice.getProductName();

                if (btName != null && btName.length() > 0) {
                    bluetooth.label.setText(mContext.getString(R.string.menu_output_bluetooth) + " (" + btName + ")");
                } else {
                    bluetooth.label.setText(R.string.menu_output_bluetooth);
                }
            } else {
                bluetooth.label.setText(R.string.menu_output_bluetooth);
            }
        }
    }

    private OptionViews bindOption(
            @NonNull final AudioOutput output,
            @IdRes final int cardId,
            @IdRes final int iconId,
            @IdRes final int labelId,
            @IdRes final int checkId
    ) {
        final OptionViews views = new OptionViews(
                mContent.findViewById(cardId),
                mContent.findViewById(iconId),
                mContent.findViewById(labelId),
                mContent.findViewById(checkId)
        );
        mOptions.put(output, views);
        views.card.setOnClickListener(v -> onOptionClicked(output));
        return views;
    }

    private void onOptionClicked(@NonNull final AudioOutput target) {
        if (target == mCurrent) {
            mSheet.cancel();
            return;
        }

        applySelection(target);
        mListener.onSelect(target);
        mContent.postDelayed(mSheet::cancel, SWITCH_DISMISS_DELAY_MS);
    }

    private void applySelection(@NonNull final AudioOutput selected) {
        for (final Map.Entry<AudioOutput, OptionViews> entry : mOptions.entrySet()) {
            styleOption(entry.getValue(), entry.getKey() == selected);
        }
    }

    private void styleOption(@NonNull final OptionViews views, final boolean selected) {
        final int bgColor = MaterialColors.getColor(
                views.card,
                selected
                        ? com.google.android.material.R.attr.colorSecondaryContainer
                        : com.google.android.material.R.attr.colorSurfaceContainerHigh,
                ContextCompat.getColor(mContext, R.color.rfm_md_secondary_container)
        );
        final int fgColor = MaterialColors.getColor(
                views.label,
                selected
                        ? com.google.android.material.R.attr.colorOnSecondaryContainer
                        : com.google.android.material.R.attr.colorOnSurface,
                ContextCompat.getColor(mContext, R.color.text_primary)
        );
        final int strokeColor = MaterialColors.getColor(
                views.card,
                com.google.android.material.R.attr.colorOutlineVariant,
                ContextCompat.getColor(mContext, R.color.rfm_md_secondary_container)
        );

        views.card.setCardBackgroundColor(bgColor);
        views.card.setStrokeWidth(selected ? 0 : Math.round(mContext.getResources().getDisplayMetrics().density));
        views.card.setStrokeColor(strokeColor);
        views.icon.setImageTintList(ColorStateList.valueOf(fgColor));
        views.label.setTextColor(fgColor);
        views.check.setImageTintList(ColorStateList.valueOf(fgColor));
        views.check.setVisibility(selected ? View.VISIBLE : View.GONE);
    }

    private static final class OptionViews {
        final MaterialCardView card;
        final ImageView icon;
        final TextView label;
        final ImageView check;

        OptionViews(
                final MaterialCardView card,
                final ImageView icon,
                final TextView label,
                final ImageView check
        ) {
            this.card = card;
            this.icon = icon;
            this.label = label;
            this.check = check;
        }
    }
}
