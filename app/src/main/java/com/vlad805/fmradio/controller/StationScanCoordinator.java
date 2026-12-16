package com.vlad805.fmradio.controller;

import android.content.Context;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.helper.ProgressDialog;
import com.vlad805.fmradio.helper.Toast;
import com.vlad805.fmradio.models.FavoriteStation;

import java.util.ArrayList;
import java.util.List;

/**
 * Coordinates the interactive FM band scan flow: confirmation dialog, live progress
 * dialog, cancellation, and persisting discovered frequencies to the active favorites list.
 */
public final class StationScanCoordinator implements EventListener {
    private final Context mContext;
    private final RadioClient mRadioClient;
    private final FavoriteController mFavoriteController;
    private final Toast mToast;

    @Nullable
    private ProgressDialog mSearchProgress;
    private boolean mSearchActive = false;
    private int mFrequencyBeforeScanKhz = 0;

    public StationScanCoordinator(
            @NonNull final Context context,
            @NonNull final RadioClient radioClient,
            @NonNull final FavoriteController favoriteController,
            @NonNull final Toast toast
    ) {
        mContext = context;
        mRadioClient = radioClient;
        mFavoriteController = favoriteController;
        mToast = toast;
    }

    public void promptAndStartScan() {
        if (mRadioClient.getState().getStatus() != TunerStatus.ENABLED) {
            mToast.text(R.string.scan_stations_error_tuner_not_enabled).show();
            return;
        }

        new MaterialAlertDialogBuilder(mContext)
                .setTitle(R.string.scan_stations_confirm_title)
                .setMessage(R.string.scan_stations_confirm_message)
                .setCancelable(false)
                .setPositiveButton(R.string.scan_stations_confirm_continue, (dialog, buttonId) -> startSearch())
                .setNegativeButton(R.string.scan_stations_confirm_discard, null)
                .setIcon(android.R.drawable.ic_dialog_alert)
                .show();
    }

    public void cancelIfActive() {
        if (mSearchActive) {
            cancelActiveSearch();
        } else {
            dismissProgress();
        }
    }

    private void startSearch() {
        mFrequencyBeforeScanKhz = mRadioClient.getState().getFrequency();
        mSearchActive = true;
        mRadioClient.hwSearch();

        dismissProgress();
        mSearchProgress = ProgressDialog.create(mContext)
                .title(R.string.scan_stations_title)
                .text(mContext.getString(R.string.scan_stations_progress_count, 0))
                .negativeButton(android.R.string.cancel, (dialog, buttonId) -> cancelActiveSearch())
                .show();
    }

    private void cancelActiveSearch() {
        mSearchActive = false;
        dismissProgress();
        mRadioClient.cancelHwSearch();
    }

    private void dismissProgress() {
        if (mSearchProgress != null) {
            mSearchProgress.hide();
            mSearchProgress = null;
        }
    }

    @Override
    public void onSearchProgress(final int count) {
        if (mSearchActive && mSearchProgress != null && count >= 0) {
            mSearchProgress.text(mContext.getString(R.string.scan_stations_progress_count, count));
        }
    }

    @Override
    public void onSearchDone(@NonNull final int[] frequencies) {
        if (!mSearchActive) {
            return;
        }

        mSearchActive = false;
        dismissProgress();

        final List<FavoriteStation> stations = new ArrayList<>(frequencies.length);

        for (final int kHz : frequencies) {
            stations.add(new FavoriteStation(kHz, ""));
        }

        mFavoriteController.replaceCurrentListStations(stations);

        if (frequencies.length > 0) {
            mRadioClient.setFrequency(frequencies[0]);
        } else if (mFrequencyBeforeScanKhz > 0) {
            mRadioClient.setFrequency(mFrequencyBeforeScanKhz);
        }

        mFrequencyBeforeScanKhz = 0;
    }

    @Override
    public void onSearchFailed() {
        if (!mSearchActive) {
            return;
        }

        mSearchActive = false;
        dismissProgress();
        mToast.text(R.string.scan_stations_failed).show();
    }

    @Override
    public void onTunerError(@NonNull final String message) {
        if (mSearchActive) {
            mSearchActive = false;
            dismissProgress();
            mToast.text(R.string.scan_stations_failed).show();
        }
    }
}
