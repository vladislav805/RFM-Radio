package com.vlad805.fmradio.view;

import android.content.Context;
import android.content.res.ColorStateList;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;

import androidx.annotation.IdRes;
import androidx.annotation.NonNull;
import androidx.core.content.ContextCompat;

import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.enums.AudioOutput;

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

    private final Context mContext;
    private final BottomSheetDialog mSheet;
    private final View mContent;
    private final AudioOutput mCurrent;
    private final OnSelectListener mListener;
    private final Map<AudioOutput, OptionViews> mOptions = new EnumMap<>(AudioOutput.class);

    public static void show(
            @NonNull final Context context,
            @NonNull final AudioOutput current,
            @NonNull final OnSelectListener onSelect
    ) {
        new AudioOutputBottomSheet(context, current, onSelect).show();
    }

    private AudioOutputBottomSheet(
            @NonNull final Context context,
            @NonNull final AudioOutput current,
            @NonNull final OnSelectListener listener
    ) {
        mContext = context;
        mCurrent = current;
        mListener = listener;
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

        applySelection(current);
    }

    private void show() {
        mSheet.show();
    }

    private void bindOption(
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
