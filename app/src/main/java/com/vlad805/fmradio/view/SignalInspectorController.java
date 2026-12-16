package com.vlad805.fmradio.view;

import android.content.Context;
import android.content.res.ColorStateList;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;

import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.preferences.BandUtils;

import java.util.List;

/**
 * Owns per-frequency signal history, the live Signal Inspector modal bottom sheet,
 * its 350 ms hold ticker, and native {@code extended_signal_info} toggling.
 */
public final class SignalInspectorController {
    public interface ExtendedSignalCallback {
        void onExtendedSignalChanged(boolean enabled);
    }

    private static final long TICK_INTERVAL_MS = 350L;

    private final Context mContext;
    private final Storage mStorage;
    private final ExtendedSignalCallback mExtendedSignalCallback;
    private final Handler mHandler = new Handler(Looper.getMainLooper());
    private final SignalHistoryBuffer mHistory = new SignalHistoryBuffer();

    @Nullable
    private RadioState mLastState;
    @Nullable
    private BottomSheetDialog mSheet;
    @Nullable
    private Runnable mUpdater;
    private boolean mExtendedEnabled = false;
    private long mLastSampleUptimeMs = 0L;

    private final Runnable mTicker = new Runnable() {
        @Override
        public void run() {
            if (mUpdater == null || mLastState == null || mLastState.getStatus() != TunerStatus.ENABLED) {
                return;
            }

            final long now = SystemClock.uptimeMillis();

            if (now - mLastSampleUptimeMs >= TICK_INTERVAL_MS) {
                final int rmssi = mLastState.getRmssi();
                final int sinr = mLastState.getSinr();

                if (rmssi != RadioState.RMSSI_UNKNOWN || sinr != RadioState.SINR_UNKNOWN) {
                    mLastSampleUptimeMs = now;
                    mHistory.record(mLastState.getFrequency(), rmssi, sinr, mLastState.isStereo(), now);
                    mUpdater.run();
                }
            }

            mHandler.postDelayed(this, TICK_INTERVAL_MS);
        }
    };

    public SignalInspectorController(
            @NonNull final Context context,
            @NonNull final Storage storage,
            @NonNull final ExtendedSignalCallback extendedSignalCallback
    ) {
        mContext = context;
        mStorage = storage;
        mExtendedSignalCallback = extendedSignalCallback;
    }

    public void onStateUpdated(@NonNull final RadioState state, final int mode) {
        mLastState = state;

        if ((mode & RadioState.SET_FREQUENCY) != 0 && state.getFrequency() != mHistory.getFrequencyKhz()) {
            mHistory.clear();
        }

        if ((mode & (RadioState.SET_RMSSI | RadioState.SET_SINR)) != 0) {
            final int rmssi = state.getRmssi();
            final int sinr = state.getSinr();

            if (rmssi != RadioState.RMSSI_UNKNOWN || sinr != RadioState.SINR_UNKNOWN) {
                final long now = SystemClock.uptimeMillis();
                mLastSampleUptimeMs = now;
                mHistory.record(state.getFrequency(), rmssi, sinr, state.isStereo(), now);
            }
        }

        if (state.getStatus() == TunerStatus.IDLE) {
            mHistory.clear();
            dismiss();
            return;
        }

        if (mUpdater != null) {
            mUpdater.run();
        }
    }

    public void show() {
        if (mLastState == null || mLastState.getStatus() != TunerStatus.ENABLED) {
            return;
        }

        if (mSheet != null && mSheet.isShowing()) {
            return;
        }

        final BottomSheetDialog sheet = new BottomSheetDialog(mContext);
        BottomSheetUtils.configureModalSheet(sheet);

        final View content = LayoutInflater.from(mContext).inflate(R.layout.bottom_sheet_signal_inspector, null);
        sheet.setContentView(content);

        final TextView freqView = content.findViewById(R.id.signal_inspector_frequency);
        final MaterialCardView stereoCard = content.findViewById(R.id.signal_inspector_stereo_card);
        final TextView stereoLabel = content.findViewById(R.id.signal_inspector_stereo_label);
        final View sinrCard = content.findViewById(R.id.signal_inspector_sinr_card);
        final View sinrDot = content.findViewById(R.id.signal_inspector_sinr_dot);
        final TextView sinrValue = content.findViewById(R.id.signal_inspector_sinr_value);
        final TextView sinrRange = content.findViewById(R.id.signal_inspector_sinr_range);
        final SignalGraphView sinrGraph = content.findViewById(R.id.signal_inspector_sinr_graph);
        final View rssiCard = content.findViewById(R.id.signal_inspector_rssi_card);
        final View rssiDot = content.findViewById(R.id.signal_inspector_rssi_dot);
        final TextView rssiValue = content.findViewById(R.id.signal_inspector_rssi_value);
        final TextView rssiRange = content.findViewById(R.id.signal_inspector_rssi_range);
        final SignalGraphView rssiGraph = content.findViewById(R.id.signal_inspector_rssi_graph);

        final int primaryColor = MaterialColors.getColor(
                content,
                androidx.appcompat.R.attr.colorPrimary,
                ContextCompat.getColor(mContext, R.color.rfm_md_primary)
        );
        final int tertiaryColor = MaterialColors.getColor(
                content,
                com.google.android.material.R.attr.colorTertiary,
                ContextCompat.getColor(mContext, R.color.rfm_md_tertiary)
        );

        final TunerDriver driver = TunerDriverDetector.getTunerDriver(mContext);
        final boolean highlightStereo = !driver.hasKnownCapabilities() || driver.supportsStereoDetection();

        sinrDot.setBackgroundTintList(ColorStateList.valueOf(primaryColor));
        sinrGraph.setMetric(SignalGraphView.Metric.SINR, primaryColor);
        sinrGraph.setHighlightStereo(highlightStereo);
        rssiGraph.setHighlightStereo(highlightStereo);

        final Runnable updater = () -> {
            final RadioState state = mLastState;

            if (state == null || state.getStatus() != TunerStatus.ENABLED) {
                return;
            }

            final int precision = mStorage.getSpacing() == BandUtils.SPACING_50kHz ? 2 : 1;
            freqView.setText(
                    Utils.getMHz(state.getFrequency(), precision).trim() + " " + mContext.getString(R.string.mhz_unit)
            );

            if (highlightStereo) {
                final boolean isStereo = state.isStereo();
                stereoCard.setVisibility(View.VISIBLE);
                stereoLabel.setText(isStereo ? R.string.stereo_mode_label : R.string.mono_mode_label);
                stereoCard.setCardBackgroundColor(MaterialColors.getColor(
                        stereoCard,
                        isStereo
                                ? com.google.android.material.R.attr.colorSecondaryContainer
                                : com.google.android.material.R.attr.colorSurfaceContainerHigh,
                        ContextCompat.getColor(mContext, R.color.rfm_md_secondary_container)
                ));
                stereoCard.setStrokeColor(MaterialColors.getColor(
                        stereoCard,
                        isStereo
                                ? com.google.android.material.R.attr.colorSecondary
                                : com.google.android.material.R.attr.colorOutlineVariant,
                        ContextCompat.getColor(mContext, R.color.rfm_md_secondary)
                ));
                stereoLabel.setTextColor(MaterialColors.getColor(
                        stereoLabel,
                        isStereo
                                ? com.google.android.material.R.attr.colorOnSecondaryContainer
                                : com.google.android.material.R.attr.colorOnSurfaceVariant,
                        ContextCompat.getColor(mContext, R.color.rfm_md_on_secondary_container)
                ));
            } else {
                stereoCard.setVisibility(View.GONE);
            }

            final int rmssi = state.getRmssi();
            final int sinr = state.getSinr();
            final boolean hasSinr = sinr != RadioState.SINR_UNKNOWN || mHistory.getMinSinr() != RadioState.SINR_UNKNOWN;
            final boolean hasRmssi = rmssi != RadioState.RMSSI_UNKNOWN || mHistory.getMinRmssi() != RadioState.RMSSI_UNKNOWN;

            final boolean showSinrCard = hasSinr || !hasRmssi;
            final boolean showRssiCard = hasRmssi;

            sinrCard.setVisibility(showSinrCard ? View.VISIBLE : View.GONE);
            rssiCard.setVisibility(showRssiCard ? View.VISIBLE : View.GONE);

            final int rssiAccent = showSinrCard ? tertiaryColor : primaryColor;
            rssiDot.setBackgroundTintList(ColorStateList.valueOf(rssiAccent));
            rssiGraph.setMetric(SignalGraphView.Metric.RMSSI, rssiAccent);

            final List<SignalHistoryBuffer.Sample> samples = mHistory.snapshot();

            if (showSinrCard) {
                if (sinr != RadioState.SINR_UNKNOWN) {
                    sinrValue.setText(mContext.getString(R.string.signal_inspector_unit_db, sinr));
                } else {
                    sinrValue.setText(R.string.rds_placeholder);
                }

                final int minSinr = mHistory.getMinSinr();
                final int maxSinr = mHistory.getMaxSinr();

                if (minSinr != RadioState.SINR_UNKNOWN && maxSinr != RadioState.SINR_UNKNOWN) {
                    sinrRange.setText(mContext.getString(R.string.signal_inspector_range, minSinr, maxSinr));
                    sinrRange.setVisibility(View.VISIBLE);
                } else {
                    sinrRange.setVisibility(View.INVISIBLE);
                }

                sinrGraph.setSamples(samples);
            }

            if (showRssiCard) {
                if (rmssi != RadioState.RMSSI_UNKNOWN) {
                    rssiValue.setText(mContext.getString(R.string.signal_inspector_unit_dbm, rmssi));
                } else {
                    rssiValue.setText(R.string.rds_placeholder);
                }

                final int minRmssi = mHistory.getMinRmssi();
                final int maxRmssi = mHistory.getMaxRmssi();

                if (minRmssi != RadioState.RMSSI_UNKNOWN && maxRmssi != RadioState.RMSSI_UNKNOWN) {
                    rssiRange.setText(mContext.getString(R.string.signal_inspector_range, minRmssi, maxRmssi));
                    rssiRange.setVisibility(View.VISIBLE);
                } else {
                    rssiRange.setVisibility(View.INVISIBLE);
                }

                rssiGraph.setSamples(samples);
            }
        };

        mSheet = sheet;
        mUpdater = updater;
        sheet.setOnDismissListener(d -> {
            mSheet = null;
            mUpdater = null;
            mHandler.removeCallbacks(mTicker);
            setExtendedEnabled(false);
        });

        setExtendedEnabled(true);
        updater.run();
        mHandler.removeCallbacks(mTicker);
        mHandler.postDelayed(mTicker, TICK_INTERVAL_MS);
        sheet.show();
    }

    public void dismiss() {
        mUpdater = null;
        mHandler.removeCallbacks(mTicker);
        setExtendedEnabled(false);

        if (mSheet != null) {
            if (mSheet.isShowing()) {
                mSheet.dismiss();
            }

            mSheet = null;
        }
    }

    private void setExtendedEnabled(final boolean enabled) {
        if (mExtendedEnabled == enabled) {
            return;
        }

        mExtendedEnabled = enabled;
        mExtendedSignalCallback.onExtendedSignalChanged(enabled);
    }
}
