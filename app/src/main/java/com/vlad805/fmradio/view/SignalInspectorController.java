package com.vlad805.fmradio.view;

import android.content.Context;
import android.content.res.ColorStateList;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.TextView;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;

import com.google.android.material.bottomsheet.BottomSheetDialog;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.button.MaterialButtonToggleGroup;
import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.preferences.BandUtils;

import java.util.Arrays;
import java.util.List;
import java.util.Locale;

/**
 * Owns per-frequency signal history, cached 50 kHz band spectrum data,
 * the live Signal Inspector / Band Spectrum modal bottom sheet,
 * its 350 ms hold ticker, and native {@code extended_signal_info} toggling.
 */
public final class SignalInspectorController {
    public interface Actions {
        void setExtendedSignalInfo(boolean enabled);

        void startSpectrum();

        void cancelSpectrum();

        boolean isSpectrumActive();

        void tuneToFrequency(int frequencyKhz);
    }

    private enum SpectrumState {
        IDLE,
        SCANNING,
        CANCELLING
    }

    private static final long TICK_INTERVAL_MS = 350L;
    private static final int TAB_SIGNAL = 0;
    private static final int TAB_SPECTRUM = 1;

    private final Context mContext;
    private final Storage mStorage;
    private final Actions mActions;
    private final Handler mHandler = new Handler(Looper.getMainLooper());
    private final SignalHistoryBuffer mHistory = new SignalHistoryBuffer();

    @Nullable
    private RadioState mLastState;
    @Nullable
    private BottomSheetDialog mSheet;
    @Nullable
    private Runnable mUpdater;
    @Nullable
    private Runnable mSpectrumUpdater;
    private boolean mExtendedEnabled = false;
    private long mLastSampleUptimeMs = 0L;
    private int mSelectedTab = TAB_SIGNAL;

    // Cached 50 kHz band spectrum state (preserved across sheet close/reopen).
    private int mSpectrumLowerKhz = 0;
    private int mSpectrumUpperKhz = 0;
    private int[] mSpectrumRmssi = new int[0];
    private int[] mSpectrumSinr = new int[0];
    private int mSpectrumPointCount = 0;
    private int mSpectrumLastFreqKhz = 0;
    private boolean mSpectrumHasSinr = false;
    private SpectrumState mSpectrumState = SpectrumState.IDLE;
    private SpectrumGraphView.Metric mSpectrumMetric = SpectrumGraphView.Metric.RMSSI;

    private boolean mPreviewActive = false;
    private int mPreviewFreqKhz = 0;
    private int mPreviewRmssi = RadioState.RMSSI_UNKNOWN;
    private int mPreviewSinr = RadioState.SINR_UNKNOWN;

    private final Runnable mTicker = new Runnable() {
        @Override
        public void run() {
            if (mUpdater == null || mLastState == null || mLastState.getStatus() != TunerStatus.ENABLED) {
                return;
            }

            final long now = SystemClock.uptimeMillis();

            if (mSpectrumState == SpectrumState.IDLE && now - mLastSampleUptimeMs >= TICK_INTERVAL_MS) {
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
            @NonNull final Actions actions
    ) {
        mContext = context;
        mStorage = storage;
        mActions = actions;
    }

    public void onStateUpdated(@NonNull final RadioState state, final int mode) {
        mLastState = state;

        if ((mode & RadioState.SET_INITIAL) != 0) {
            if (!mActions.isSpectrumActive()) {
                mSpectrumState = SpectrumState.IDLE;
            } else if (mSpectrumState == SpectrumState.IDLE) {
                mSpectrumState = SpectrumState.SCANNING;
            }
        }

        if ((mode & RadioState.SET_FREQUENCY) != 0 && state.getFrequency() != mHistory.getFrequencyKhz()) {
            mHistory.clear();
        }

        if (mSpectrumState == SpectrumState.IDLE && (mode & (RadioState.SET_RMSSI | RadioState.SET_SINR)) != 0) {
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
            mSpectrumState = SpectrumState.IDLE;
            clearSpectrumCache();
            dismiss();
            return;
        }

        if (mUpdater != null) {
            mUpdater.run();
        }

        if (mSpectrumUpdater != null
                && (mode & (RadioState.SET_INITIAL | RadioState.SET_FREQUENCY | RadioState.SET_RECORDING)) != 0) {
            mSpectrumUpdater.run();
        }
    }

    public void onSpectrumPoint(final int frequencyKhz, final int rmssi, final int sinr) {
        if (mSpectrumState == SpectrumState.CANCELLING) {
            return;
        }

        ensureSpectrumBounds();

        if (mSpectrumRmssi.length == 0 || frequencyKhz < mSpectrumLowerKhz || frequencyKhz > mSpectrumUpperKhz) {
            return;
        }

        final int idx = Math.round((frequencyKhz - mSpectrumLowerKhz) / (float) SpectrumGraphView.SPECTRUM_STEP_KHZ);

        if (idx < 0 || idx >= mSpectrumRmssi.length) {
            return;
        }

        final boolean wasEmpty = mSpectrumRmssi[idx] == RadioState.RMSSI_UNKNOWN
                && mSpectrumSinr[idx] == RadioState.SINR_UNKNOWN;
        mSpectrumRmssi[idx] = rmssi;
        mSpectrumSinr[idx] = sinr;

        if (wasEmpty && (rmssi != RadioState.RMSSI_UNKNOWN || sinr != RadioState.SINR_UNKNOWN)) {
            mSpectrumPointCount++;
        }

        if (sinr != RadioState.SINR_UNKNOWN) {
            mSpectrumHasSinr = true;
        }

        mSpectrumLastFreqKhz = frequencyKhz;

        if (mSpectrumUpdater != null) {
            mSpectrumUpdater.run();
        }
    }

    public void onSpectrumDone(final boolean cancelled) {
        mSpectrumState = SpectrumState.IDLE;

        if (mSpectrumUpdater != null) {
            mSpectrumUpdater.run();
        }
    }

    public void show() {
        if (mLastState == null || mLastState.getStatus() != TunerStatus.ENABLED) {
            return;
        }

        if (mSheet != null && mSheet.isShowing()) {
            return;
        }

        ensureSpectrumBounds();

        final BottomSheetDialog sheet = new BottomSheetDialog(mContext);
        BottomSheetUtils.configureModalSheet(sheet);

        final View content = LayoutInflater.from(mContext).inflate(R.layout.bottom_sheet_signal_inspector, null);
        sheet.setContentView(content);

        final TextView freqView = content.findViewById(R.id.signal_inspector_frequency);
        final MaterialCardView stereoCard = content.findViewById(R.id.signal_inspector_stereo_card);
        final TextView stereoLabel = content.findViewById(R.id.signal_inspector_stereo_label);
        final MaterialButtonToggleGroup tabGroup = content.findViewById(R.id.signal_inspector_tab_group);
        final View signalContainer = content.findViewById(R.id.signal_inspector_signal_container);
        final View spectrumContainer = content.findViewById(R.id.signal_inspector_spectrum_container);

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

        final TextView spectrumReadout = content.findViewById(R.id.signal_inspector_spectrum_readout);
        final MaterialButton spectrumAction = content.findViewById(R.id.signal_inspector_spectrum_action);
        final LinearProgressIndicator spectrumProgress = content.findViewById(R.id.signal_inspector_spectrum_progress);
        final View spectrumToolbar = content.findViewById(R.id.signal_inspector_spectrum_toolbar);
        final MaterialButtonToggleGroup spectrumMetricGroup =
                content.findViewById(R.id.signal_inspector_spectrum_metric_group);
        final MaterialButton spectrumZoomReset = content.findViewById(R.id.signal_inspector_spectrum_zoom_reset);
        final SpectrumGraphView spectrumGraph = content.findViewById(R.id.signal_inspector_spectrum_graph);
        final TextView spectrumHint = content.findViewById(R.id.signal_inspector_spectrum_hint);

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
        if (driver == TunerDriver.MEDIATEK) {
            mSelectedTab = TAB_SIGNAL;
            tabGroup.setVisibility(View.GONE);
        }
        final boolean highlightStereo = !driver.hasKnownCapabilities() || driver.supportsStereoDetection();

        sinrDot.setBackgroundTintList(ColorStateList.valueOf(primaryColor));
        sinrGraph.setMetric(SignalGraphView.Metric.SINR, primaryColor);
        sinrGraph.setHighlightStereo(highlightStereo);
        rssiGraph.setHighlightStereo(highlightStereo);

        final Runnable applyTabVisibility = () -> {
            final boolean showSpectrum = mSelectedTab == TAB_SPECTRUM;
            signalContainer.setVisibility(showSpectrum ? View.GONE : View.VISIBLE);
            spectrumContainer.setVisibility(showSpectrum ? View.VISIBLE : View.GONE);
        };

        tabGroup.check(mSelectedTab == TAB_SPECTRUM
                ? R.id.signal_inspector_tab_spectrum
                : R.id.signal_inspector_tab_signal);
        applyTabVisibility.run();

        tabGroup.addOnButtonCheckedListener((group, checkedId, isChecked) -> {
            if (!isChecked) {
                return;
            }

            mSelectedTab = checkedId == R.id.signal_inspector_tab_spectrum ? TAB_SPECTRUM : TAB_SIGNAL;
            applyTabVisibility.run();

            if (mSelectedTab == TAB_SPECTRUM && mSpectrumUpdater != null) {
                mSpectrumUpdater.run();
            }
        });

        final boolean driverMaySupportSinr = driver != TunerDriver.V4L2_RTC6226;

        spectrumMetricGroup.check(mSpectrumMetric == SpectrumGraphView.Metric.SINR
                ? R.id.signal_inspector_spectrum_metric_sinr
                : R.id.signal_inspector_spectrum_metric_rmssi);
        spectrumGraph.setMetric(mSpectrumMetric);

        final Runnable updateZoomButton = () -> {
            final float zoom = spectrumGraph.getZoom();

            if (zoom > 1.05f) {
                spectrumZoomReset.setText(String.format(Locale.US, "%.1f× ✕", zoom));
                spectrumZoomReset.setVisibility(View.VISIBLE);
            } else {
                spectrumZoomReset.setVisibility(View.GONE);
            }

            final boolean showMetricToggle = mSpectrumHasSinr
                    || (mSpectrumPointCount == 0 && driverMaySupportSinr);
            spectrumMetricGroup.setVisibility(showMetricToggle ? View.VISIBLE : View.GONE);
            spectrumToolbar.setVisibility(
                    (showMetricToggle || spectrumZoomReset.getVisibility() == View.VISIBLE)
                            ? View.VISIBLE
                            : View.GONE
            );
        };

        spectrumMetricGroup.addOnButtonCheckedListener((group, checkedId, isChecked) -> {
            if (!isChecked) {
                return;
            }

            mSpectrumMetric = checkedId == R.id.signal_inspector_spectrum_metric_sinr
                    ? SpectrumGraphView.Metric.SINR
                    : SpectrumGraphView.Metric.RMSSI;
            spectrumGraph.setMetric(mSpectrumMetric);
        });

        spectrumZoomReset.setOnClickListener(v -> spectrumGraph.resetZoom());

        final Runnable spectrumUpdater = () -> {
            ensureSpectrumBounds();
            final int snapStep = BandUtils.getSpacing(mStorage.getSpacing());
            spectrumGraph.setBandBounds(mSpectrumLowerKhz, mSpectrumUpperKhz, snapStep);

            if (mLastState != null) {
                spectrumGraph.setCurrentFrequency(mLastState.getFrequency());
            }

            if (!mSpectrumHasSinr && mSpectrumPointCount > 0 && mSpectrumMetric == SpectrumGraphView.Metric.SINR) {
                mSpectrumMetric = SpectrumGraphView.Metric.RMSSI;
                spectrumMetricGroup.check(R.id.signal_inspector_spectrum_metric_rmssi);
            }

            final boolean spectrumBusy = mSpectrumState != SpectrumState.IDLE;
            final boolean recording = mLastState != null && mLastState.isRecording();

            spectrumGraph.setMetric(mSpectrumMetric);
            spectrumGraph.setSpectrumData(
                    mSpectrumLowerKhz,
                    mSpectrumUpperKhz,
                    mSpectrumRmssi,
                    mSpectrumSinr,
                    mSpectrumPointCount,
                    mSpectrumLastFreqKhz,
                    spectrumBusy
            );
            updateZoomButton.run();

            if (mSpectrumState == SpectrumState.SCANNING) {
                spectrumAction.setText(R.string.signal_inspector_spectrum_stop);
                spectrumAction.setEnabled(true);
                spectrumAction.setAlpha(1f);
                spectrumProgress.setVisibility(View.VISIBLE);
                final int total = Math.max(1, mSpectrumRmssi.length);
                final int pct = Math.min(100, Math.round((mSpectrumPointCount * 100f) / total));
                spectrumProgress.setProgress(pct);
                spectrumHint.setText(R.string.signal_inspector_spectrum_hint_muted);
            } else if (mSpectrumState == SpectrumState.CANCELLING) {
                spectrumAction.setText(R.string.signal_inspector_spectrum_stop);
                spectrumAction.setEnabled(false);
                spectrumAction.setAlpha(1f);
                spectrumProgress.setVisibility(View.VISIBLE);
                spectrumHint.setText(R.string.signal_inspector_spectrum_hint_muted);
            } else {
                spectrumAction.setText(mSpectrumPointCount > 0
                        ? R.string.signal_inspector_spectrum_rescan
                        : R.string.signal_inspector_spectrum_scan);
                spectrumAction.setEnabled(true);
                spectrumAction.setAlpha(recording ? 0.45f : 1f);
                spectrumProgress.setVisibility(View.GONE);
                spectrumHint.setText(R.string.signal_inspector_spectrum_hint_tune);
            }

            if (mPreviewActive) {
                spectrumReadout.setText(formatPointReadout(mPreviewFreqKhz, mPreviewRmssi, mPreviewSinr));
            } else if (spectrumBusy) {
                final int total = Math.max(1, mSpectrumRmssi.length);
                final int pct = Math.min(100, Math.round((mSpectrumPointCount * 100f) / total));
                final int freqForText = mSpectrumLastFreqKhz > 0 ? mSpectrumLastFreqKhz : mSpectrumLowerKhz;
                spectrumReadout.setText(mContext.getString(
                        R.string.signal_inspector_spectrum_scanning,
                        String.format(Locale.US, "%6.2f", freqForText / 1000.0),
                        pct
                ));
            } else {
                spectrumReadout.setText(R.string.signal_inspector_spectrum_step_label);
            }
        };

        spectrumAction.setOnClickListener(v -> {
            if (mSpectrumState == SpectrumState.SCANNING) {
                requestSpectrumCancel();
                spectrumUpdater.run();
            } else if (mSpectrumState == SpectrumState.IDLE) {
                if (mLastState != null && mLastState.isRecording()) {
                    Toast.makeText(
                            mContext,
                            R.string.signal_inspector_spectrum_hint_recording,
                            Toast.LENGTH_SHORT
                    ).show();
                    return;
                }

                startSpectrumSweep();
                spectrumUpdater.run();
            }
        });

        spectrumGraph.setOnFrequencyInteractionListener(new SpectrumGraphView.OnFrequencyInteractionListener() {
            @Override
            public void onPreview(final int frequencyKhz, final int rmssi, final int sinr) {
                mPreviewActive = true;
                mPreviewFreqKhz = frequencyKhz;
                mPreviewRmssi = rmssi;
                mPreviewSinr = sinr;
                spectrumUpdater.run();
            }

            @Override
            public void onPreviewCleared() {
                mPreviewActive = false;
                spectrumUpdater.run();
            }

            @Override
            public void onSelectFrequency(final int frequencyKhz) {
                if (mSpectrumState != SpectrumState.IDLE) {
                    return;
                }

                mActions.tuneToFrequency(frequencyKhz);
                spectrumUpdater.run();
            }

            @Override
            public void onZoomChanged(final float zoom) {
                updateZoomButton.run();
            }
        });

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
                    rssiValue.setText(driver == TunerDriver.MEDIATEK
                            ? String.valueOf(rmssi)
                            : mContext.getString(R.string.signal_inspector_unit_dbm, rmssi));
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
        mSpectrumUpdater = spectrumUpdater;
        sheet.setOnDismissListener(d -> {
            mSheet = null;
            mUpdater = null;
            mSpectrumUpdater = null;
            mPreviewActive = false;
            mHandler.removeCallbacks(mTicker);
            setExtendedEnabled(false);

            requestSpectrumCancel();
        });

        setExtendedEnabled(true);
        updater.run();
        spectrumUpdater.run();
        mHandler.removeCallbacks(mTicker);
        mHandler.postDelayed(mTicker, TICK_INTERVAL_MS);
        sheet.show();
    }

    public void dismiss() {
        mUpdater = null;
        mSpectrumUpdater = null;
        mPreviewActive = false;
        mHandler.removeCallbacks(mTicker);
        setExtendedEnabled(false);
        requestSpectrumCancel();

        if (mSheet != null) {
            if (mSheet.isShowing()) {
                mSheet.dismiss();
            }

            mSheet = null;
        }
    }

    private void requestSpectrumCancel() {
        if (mSpectrumState != SpectrumState.SCANNING) {
            return;
        }

        mSpectrumState = SpectrumState.CANCELLING;
        mActions.cancelSpectrum();
    }

    private void startSpectrumSweep() {
        if (mSpectrumState != SpectrumState.IDLE) {
            return;
        }

        clearSpectrumCache();
        ensureSpectrumBounds();
        mSpectrumState = SpectrumState.SCANNING;
        mActions.startSpectrum();
    }

    private void ensureSpectrumBounds() {
        final BandUtils.BandLimit band = BandUtils.getBandLimit(
                mStorage.getRegion(),
                TunerDriverDetector.getTunerDriver(mContext)
        );

        if (band.lower != mSpectrumLowerKhz || band.upper != mSpectrumUpperKhz || mSpectrumRmssi.length == 0) {
            mSpectrumLowerKhz = band.lower;
            mSpectrumUpperKhz = band.upper;
            final int count = ((band.upper - band.lower) / SpectrumGraphView.SPECTRUM_STEP_KHZ) + 1;
            mSpectrumRmssi = new int[count];
            mSpectrumSinr = new int[count];
            Arrays.fill(mSpectrumRmssi, RadioState.RMSSI_UNKNOWN);
            Arrays.fill(mSpectrumSinr, RadioState.SINR_UNKNOWN);
            mSpectrumPointCount = 0;
            mSpectrumLastFreqKhz = 0;
        }
    }

    private void clearSpectrumCache() {
        Arrays.fill(mSpectrumRmssi, RadioState.RMSSI_UNKNOWN);
        Arrays.fill(mSpectrumSinr, RadioState.SINR_UNKNOWN);
        mSpectrumPointCount = 0;
        mSpectrumLastFreqKhz = 0;
        mSpectrumHasSinr = false;
    }

    @NonNull
    private String formatPointReadout(final int freqKhz, final int rmssi, final int sinr) {
        final StringBuilder sb = new StringBuilder();
        sb.append(String.format(Locale.US, "%6.2f", freqKhz / 1000.0))
                .append(' ')
                .append(mContext.getString(R.string.mhz_unit));

        if (rmssi != RadioState.RMSSI_UNKNOWN) {
            final int targetLen = mContext.getString(R.string.signal_inspector_unit_dbm, -100).length();
            final String text = mContext.getString(R.string.signal_inspector_unit_dbm, rmssi);
            sb.append(" · ").append(padLeft(text, targetLen));
        }

        if (sinr != RadioState.SINR_UNKNOWN) {
            final int targetLen = mContext.getString(R.string.signal_inspector_unit_db, -10).length();
            final String text = mContext.getString(R.string.signal_inspector_unit_db, sinr);
            sb.append(" · ").append(padLeft(text, targetLen));
        }

        return sb.toString();
    }

    @NonNull
    private static String padLeft(@NonNull final String text, final int minLength) {
        final int pad = minLength - text.length();

        if (pad <= 0) {
            return text;
        }

        final StringBuilder sb = new StringBuilder(minLength);

        for (int i = 0; i < pad; i++) {
            sb.append(' ');
        }

        sb.append(text);
        return sb.toString();
    }

    private void setExtendedEnabled(final boolean enabled) {
        if (mExtendedEnabled == enabled) {
            return;
        }

        mExtendedEnabled = enabled;
        mActions.setExtendedSignalInfo(enabled);
    }
}
