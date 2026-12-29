package com.vlad805.fmradio.activity;

import android.annotation.SuppressLint;
import android.content.Intent;
import android.os.Bundle;
import android.view.Menu;
import android.view.View;

import androidx.activity.OnBackPressedCallback;
import androidx.annotation.NonNull;
import androidx.appcompat.app.AppCompatActivity;
import androidx.appcompat.widget.PopupMenu;

import com.google.android.material.color.DynamicColors;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;

import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.controller.EventListener;
import com.vlad805.fmradio.controller.FavoriteController;
import com.vlad805.fmradio.controller.RadioClient;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.StateListener;
import com.vlad805.fmradio.controller.StationScanCoordinator;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.enums.Direction;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.RadioPermissionHelper;
import com.vlad805.fmradio.helper.Toast;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.models.FavoriteStation;
import com.vlad805.fmradio.preferences.BandUtils;
import com.vlad805.fmradio.service.audio.AudioOutput;
import com.vlad805.fmradio.view.AudioOutputBottomSheet;
import com.vlad805.fmradio.view.FavoriteListsBottomSheet;
import com.vlad805.fmradio.view.FavoritesRecyclerView;
import com.vlad805.fmradio.view.FavoritesView;
import com.vlad805.fmradio.view.FrequencyDialView;
import com.vlad805.fmradio.view.MainControlsView;
import com.vlad805.fmradio.view.RadioUIView;
import com.vlad805.fmradio.view.SignalInspectorController;

import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

import static com.vlad805.fmradio.Utils.alert;

@SuppressLint("NonConstantResourceId")
public class MainActivity extends AppCompatActivity implements View.OnClickListener, StateListener {
    private static final int MENU_SETTINGS = 1;
    private static final int MENU_RECORDINGS = 3;
    private static final int REQUEST_CODE_SETTINGS_CHANGED = 1050;

    private Storage mStorage;
    private Toast mToast;
    private RadioClient mRadioClient;
    private FavoriteController mFavoriteController;
    private RadioPermissionHelper mPermissions;
    private StationScanCoordinator mScanCoordinator;
    private SignalInspectorController mSignalInspector;
    private AudioOutputBottomSheet mAudioOutputSheet;

    private RadioUIView mFrequencyInfo;
    private MainControlsView mControls;
    private FrequencyDialView mSeek;
    private FavoritesView mFavoritesView;

    private RadioState mLastState;
    private boolean mAutoStartupChecked = false;

    private final OnBackPressedCallback mFavoritesEditBackCallback = new OnBackPressedCallback(false) {
        @Override
        public void handleOnBackPressed() {
            if (mFavoritesView != null && mFavoritesView.isEditMode()) {
                mFavoritesView.exitEditMode();
            }
        }
    };

    private final FavoriteController.OnFavoritesChangeListener mFavoritesListener =
            (currentListName, stations) -> updateFavoriteFrequencyMarkers(stations);

    private final FrequencyDialView.OnFrequencyChangedListener mOnFrequencyChanged = new FrequencyDialView.OnFrequencyChangedListener() {
        @Override
        public void onPreview(final int kHz) {
            mFrequencyInfo.setFrequency(kHz);
            mFavoritesView.setActiveFrequency(kHz);
        }

        @Override
        public void onChanged(final int kHz) {
            mFrequencyInfo.setFrequency(kHz);
            mFavoritesView.setActiveFrequency(kHz);

            if (mRadioClient.getState().getFrequency() == kHz) {
                return;
            }

            mRadioClient.setFrequency(kHz);
        }
    };

    @Override
    protected void onCreate(final Bundle savedInstanceState) {
        DynamicColors.applyToActivityIfAvailable(this);
        super.onCreate(savedInstanceState);

        mStorage = Storage.get(this);

        if (!mStorage.isOnboardingCompleted()) {
            startActivity(OnboardingActivity.createIntent(this)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
            finish();
            return;
        }

        if (!Utils.isRootEnvironmentAvailable()) {
            startActivity(StartupBlockedActivity.forMissingRoot(this)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
            finish();
            return;
        }

        if (TunerDriverDetector.getTunerDriver(this) == TunerDriver.NONE) {
            startActivity(StartupBlockedActivity.forUnsupportedDevice(this)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
            finish();
            return;
        }

        setContentView(R.layout.activity_main);

        mToast = Toast.create(this);
        mFavoriteController = FavoriteController.get(this);
        mPermissions = new RadioPermissionHelper(this, mToast);
        mRadioClient = new RadioClient(this, this, new EventListener() {
            @Override
            public void onSearchProgress(final int count) {
                if (mScanCoordinator != null) {
                    mScanCoordinator.onSearchProgress(count);
                }
            }

            @Override
            public void onSearchDone(@NonNull final int[] frequencies) {
                if (mScanCoordinator != null) {
                    mScanCoordinator.onSearchDone(frequencies);
                }
            }

            @Override
            public void onSearchFailed() {
                if (mScanCoordinator != null) {
                    mScanCoordinator.onSearchFailed();
                }
            }

            @Override
            public void onSpectrumPoint(final int frequencyKhz, final int rmssi, final int sinr) {
                if (mSignalInspector != null) {
                    mSignalInspector.onSpectrumPoint(frequencyKhz, rmssi, sinr);
                }
            }

            @Override
            public void onSpectrumDone(final boolean cancelled) {
                if (mSignalInspector != null) {
                    mSignalInspector.onSpectrumDone(cancelled);
                }
            }

            @Override
            public void onTunerError(@NonNull final String message) {
                if (mScanCoordinator != null) {
                    mScanCoordinator.onTunerError(message);
                }
            }
        });
        mScanCoordinator = new StationScanCoordinator(this, mRadioClient, mFavoriteController, mToast);
        mSignalInspector = new SignalInspectorController(this, mStorage, new SignalInspectorController.Actions() {
            @Override
            public void setExtendedSignalInfo(final boolean enabled) {
                mRadioClient.setExtendedSignalInfo(enabled);
            }

            @Override
            public void startSpectrum() {
                mRadioClient.startSpectrum();
            }

            @Override
            public void cancelSpectrum() {
                mRadioClient.cancelSpectrum();
            }

            @Override
            public boolean isSpectrumActive() {
                return mRadioClient.isSpectrumActive();
            }

            @Override
            public void tuneToFrequency(final int frequencyKhz) {
                mRadioClient.setFrequency(frequencyKhz);
            }
        });

        initUserInterface();
        getOnBackPressedDispatcher().addCallback(this, mFavoritesEditBackCallback);
        mFavoriteController.addOnChangeListener(mFavoritesListener);

        mControls.setEnabledUi(false);
        mFrequencyInfo.showStatus(R.string.status_tuner_stopped);
    }

    private void initUserInterface() {
        final View root = findViewById(R.id.main_root);
        mFrequencyInfo = new RadioUIView(root);
        mControls = new MainControlsView(root, this);

        mFavoritesView = findViewById(R.id.favorite_list);
        mFavoritesView.setOnFavoritesChangedListener(this::updateFavoriteFrequencyMarkers);
        mFavoritesView.setOnErrorListener(message -> mToast.text(message).show());
        mFavoritesView.setOnListSelectorClickListener(() -> FavoriteListsBottomSheet.show(getSupportFragmentManager()));
        mFavoritesView.setOnEditModeChangeListener(mFavoritesEditBackCallback::setEnabled);
        mFavoritesView.setOnScanClickListener(() -> mScanCoordinator.promptAndStartScan());
        mFavoritesView.setOnStationActionListener(new FavoritesRecyclerView.OnStationActionListener() {
            @Override
            public void onStationSelected(@NonNull final FavoriteStation station) {
                mRadioClient.setFrequency(station.getFrequency());
            }

            @Override
            public void onAddCurrentStationRequested() {
                final RadioState state = mRadioClient.getState();
                mFavoritesView.promptAddStation(state.getFrequency(), state.getPs());
            }
        });

        mSeek = findViewById(R.id.frequency_seek);

        final int kHz = mStorage.getLastFrequency();
        mFrequencyInfo.setFrequency(kHz);
        mSeek.setFrequency(kHz);
        mFavoritesView.setActiveFrequency(kHz);
        mFavoritesView.reload(false);
        updateFavoriteFrequencyMarkers();
    }

    @Override
    protected void onStart() {
        super.onStart();

        if (mRadioClient != null) {
            mRadioClient.connect();
        }
    }

    @Override
    protected void onResume() {
        super.onResume();

        reloadPreferences();
        mFavoritesView.reload(false);
    }

    @Override
    protected void onStop() {
        if (mSignalInspector != null) {
            mSignalInspector.dismiss();
        }

        if (mScanCoordinator != null) {
            mScanCoordinator.cancelIfActive();
        }

        if (mRadioClient != null) {
            mRadioClient.disconnect();
        }

        super.onStop();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();

        if (mScanCoordinator != null) {
            mScanCoordinator.cancelIfActive();
        }

        if (mSignalInspector != null) {
            mSignalInspector.dismiss();
        }

        if (mControls != null) {
            mControls.release();
        }

        if (mFrequencyInfo != null) {
            mFrequencyInfo.release();
        }

        if (mFavoriteController != null) {
            mFavoriteController.removeOnChangeListener(mFavoritesListener);
        }
    }

    @Override
    protected void onActivityResult(final int requestCode, final int resultCode, final Intent data) {
        if (requestCode == REQUEST_CODE_SETTINGS_CHANGED
                && resultCode == RESULT_OK
                && data != null
                && data.getBooleanExtra("changed", false)) {
            alert(
                    this,
                    R.string.main_warning_pref_changed_title,
                    R.string.main_warning_pref_changed_content,
                    android.R.string.ok
            );
        }

        super.onActivityResult(requestCode, resultCode, data);
    }

    @Override
    public void onRequestPermissionsResult(
            final int requestCode,
            @NonNull final String[] permissions,
            @NonNull final int[] grantResults
    ) {
        if (mPermissions != null) {
            mPermissions.onRequestPermissionsResult(requestCode);
        }

        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
    }

    @Override
    public void onClick(final View view) {
        final int id = view.getId();

        if (id == R.id.ctl_toggle) {
            switch (mRadioClient.getState().getStatus()) {
                case IDLE: {
                    mPermissions.runWithPlaybackPermission(this::startRadio);
                    break;
                }

                case ENABLED: {
                    mControls.setEnabledToggleButton(false);
                    mRadioClient.disable();
                    break;
                }
            }
        } else if (id == R.id.ctl_go_down) {
            mRadioClient.jump(Direction.DOWN);
        } else if (id == R.id.ctl_go_up) {
            mRadioClient.jump(Direction.UP);
        } else if (id == R.id.ctl_seek_down) {
            mControls.beginPowerSeekProgress();
            mRadioClient.hwSeek(Direction.DOWN);
            mFrequencyInfo.showStatus(R.string.status_searching_station);
        } else if (id == R.id.ctl_seek_up) {
            mControls.beginPowerSeekProgress();
            mRadioClient.hwSeek(Direction.UP);
            mFrequencyInfo.showStatus(R.string.status_searching_station);
        } else if (id == R.id.btn_record) {
            toggleRecording();
        } else if (id == R.id.btn_audio_output) {
            if (mLastState != null && mLastState.getStatus() == TunerStatus.ENABLED) {
                if (mAudioOutputSheet != null) {
                    mAudioOutputSheet.dismiss();
                }

                final AudioOutput current = mLastState.getAudioOutput();
                mAudioOutputSheet = AudioOutputBottomSheet.show(
                        this,
                        current,
                        selected -> {
                            if (selected == AudioOutput.BLUETOOTH) {
                                mPermissions.runWithBluetoothOutputPermission(
                                        () -> mRadioClient.setAudioOutput(AudioOutput.BLUETOOTH)
                                );
                            } else {
                                mRadioClient.setAudioOutput(selected);
                            }
                        },
                        () -> mAudioOutputSheet = null
                );
            }
        } else if (id == R.id.btn_settings_menu) {
            showSettingsPopupMenu(view);
        } else if (id == R.id.af_badge_card) {
            showAfFrequenciesDialog();
        } else if (id == R.id.signal_strength) {
            mSignalInspector.show();
        }
    }

    private void startRadio() {
        mControls.setEnabledToggleButton(false);
        mRadioClient.enable();
    }

    private void toggleRecording() {
        if (mRadioClient.getState().getStatus() != TunerStatus.ENABLED) {
            return;
        }

        if (mRadioClient.getState().isRecording()) {
            mRadioClient.stopRecord();
            return;
        }

        mPermissions.runWithRecordingPermissions(mRadioClient::startRecord);
    }

    private void showSettingsPopupMenu(final View anchor) {
        final PopupMenu popup = new PopupMenu(this, anchor);
        final Menu menu = popup.getMenu();

        menu.add(0, MENU_RECORDINGS, 1, R.string.recordings_title);
        menu.add(0, MENU_SETTINGS, 2, R.string.menu_settings);

        popup.setOnMenuItemClickListener(item -> {
            final int itemId = item.getItemId();

            if (itemId == MENU_RECORDINGS) {
                startActivity(RecordingsActivity.createIntent(this, null));
                return true;
            } else if (itemId == MENU_SETTINGS) {
                startActivityForResult(new Intent(this, SettingsActivity.class), REQUEST_CODE_SETTINGS_CHANGED);
                return true;
            }

            return false;
        });

        popup.show();
    }

    private void showAfFrequenciesDialog() {
        final int[] rawAf = mLastState != null ? mLastState.getAf() : null;

        if (rawAf == null || rawAf.length == 0) {
            new MaterialAlertDialogBuilder(this)
                    .setTitle(R.string.rds_af_dialog_title)
                    .setMessage(R.string.rds_af_dialog_empty)
                    .setPositiveButton(android.R.string.ok, null)
                    .show();
            return;
        }

        final int[] sortedAf = Arrays.copyOf(rawAf, rawAf.length);
        Arrays.sort(sortedAf);

        final int precision = mStorage.getSpacing() == BandUtils.SPACING_50kHz ? 2 : 1;
        final String[] labels = new String[sortedAf.length];

        for (int i = 0; i < sortedAf.length; i++) {
            labels[i] = Utils.getMHz(sortedAf[i], precision).trim() + " MHz";
        }

        new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.rds_af_dialog_title)
                .setItems(labels, (dialog, which) -> {
                    if (which >= 0 && which < sortedAf.length && mRadioClient.getState().getStatus() == TunerStatus.ENABLED) {
                        mRadioClient.setFrequency(sortedAf[which]);
                    }
                })
                .setPositiveButton(android.R.string.ok, null)
                .show();
    }

    private void reloadPreferences() {
        final int regionPref = mStorage.getRegion();
        final int spacingPref = mStorage.getSpacing();

        final BandUtils.BandLimit bandLimit = BandUtils.getBandLimit(regionPref, TunerDriverDetector.getTunerDriver(this));
        final int spacing = BandUtils.getSpacing(spacingPref);

        mSeek.setMinMaxValue(bandLimit.lower, bandLimit.upper, spacing);
        mSeek.setOnFrequencyChangeListener(mOnFrequencyChanged);

        if (mFavoritesView != null) {
            mFavoritesView.setColumnCount(mStorage.getFavoritesColumns());
        }

        if (mFrequencyInfo != null) {
            mFrequencyInfo.refreshCtDisplayMode();
        }

        updateFavoriteFrequencyMarkers();
    }

    private void updateFavoriteFrequencyMarkers() {
        if (mFavoriteController == null) {
            return;
        }

        updateFavoriteFrequencyMarkers(mFavoriteController.getStationsInCurrentList());
    }

    private void updateFavoriteFrequencyMarkers(final List<FavoriteStation> stations) {
        if (mSeek == null || stations == null) {
            return;
        }

        final Map<Integer, String> favoriteMap = new HashMap<>();

        for (final FavoriteStation station : stations) {
            favoriteMap.put(station.getFrequency(), station.getTitle());
        }

        mSeek.setFavoriteStations(favoriteMap);
    }

    @Override
    public void onStateUpdated(@NonNull final RadioState state, final int mode) {
        mLastState = state;
        mControls.setLastState(state);
        final boolean isInitial = (mode & RadioState.SET_INITIAL) != 0;

        if ((mode & (RadioState.SET_RMSSI | RadioState.SET_SINR)) != 0) {
            mControls.updateSignalMetrics(state.getRmssi(), state.getSinr());
        }

        if ((mode & RadioState.SET_AF) != 0 || isInitial) {
            mControls.updateAfUi(state.getAf());
        }

        if ((mode & RadioState.SET_STATUS) != 0) {
            handleChangingState(state.getStatus());

            if (isInitial) {
                if (!mAutoStartupChecked) {
                    mAutoStartupChecked = true;

                    if (mStorage.isAutoStartupEnabled() && state.getStatus() == TunerStatus.IDLE) {
                        mPermissions.runWithPlaybackPermission(this::startRadio);
                    }
                }
            }

            if (!isInitial || state.getStatus() != TunerStatus.ENABLED) {
                if (isInitial && state.getFrequency() > 0 && !mSeek.isUserInteracting()) {
                    mFrequencyInfo.setFrequency(state.getFrequency());
                    mSeek.setFrequency(state.getFrequency());
                    mFavoritesView.setActiveFrequency(state.getFrequency());
                }

                if (isInitial || (mode & RadioState.SET_STEREO) != 0) {
                    mControls.updateStereoUi(state.isStereo());
                }

                if (isInitial || (mode & RadioState.SET_AUDIO_OUTPUT) != 0) {
                    updateAudioOutputUi(state.getAudioOutput());
                }

                if (isInitial || (mode & RadioState.SET_RECORDING) != 0) {
                    mControls.updateRecordingUi(state);
                }

                mSignalInspector.onStateUpdated(state, mode);
                return;
            }
        }

        if ((mode & RadioState.SET_FREQUENCY) != 0) {
            mControls.clearPowerSeekProgress();

            if (state.getStatus() == TunerStatus.ENABLED) {
                mFrequencyInfo.hideStatus();
            }

            if (!mSeek.isUserInteracting() && state.getFrequency() > 0) {
                mFrequencyInfo.setFrequency(state.getFrequency());
                mSeek.setFrequency(state.getFrequency());
                mFavoritesView.setActiveFrequency(state.getFrequency());
            }

            mFrequencyInfo.setRadioState(state);
        }

        if (
                (mode & RadioState.SET_PS) != 0 ||
                (mode & RadioState.SET_PI) != 0 ||
                (mode & RadioState.SET_RT) != 0 ||
                (mode & RadioState.SET_PTY) != 0 ||
                (mode & RadioState.SET_PTYN) != 0 ||
                (mode & RadioState.SET_CT) != 0 ||
                (mode & RadioState.SET_TP) != 0 ||
                (mode & RadioState.SET_TA) != 0 ||
                (mode & RadioState.SET_MS) != 0 ||
                (mode & RadioState.SET_COUNTRY) != 0 ||
                (mode & RadioState.SET_RT_PLUS) != 0
        ) {
            mFrequencyInfo.setRadioState(state);
        }

        if ((mode & RadioState.SET_STEREO) != 0 || isInitial) {
            mControls.updateStereoUi(state.isStereo());
        }

        if ((mode & RadioState.SET_AUDIO_OUTPUT) != 0 || isInitial) {
            updateAudioOutputUi(state.getAudioOutput());
        }

        if ((mode & RadioState.SET_RECORDING) != 0 || isInitial) {
            mControls.updateRecordingUi(state);
        }

        mSignalInspector.onStateUpdated(state, mode);
    }

    private void updateAudioOutputUi(@NonNull final AudioOutput output) {
        mControls.updateAudioOutputUi(output);

        if (mAudioOutputSheet != null) {
            mAudioOutputSheet.updateCurrent(output);
        }
    }

    private void handleChangingState(final TunerStatus status) {
        mControls.resetPowerSeekingIfNotEnabled(status);

        switch (status) {
            case IDLE: {
                if (mAudioOutputSheet != null) {
                    mAudioOutputSheet.dismiss();
                }

                mControls.setEnabledUi(false);
                mFrequencyInfo.clearMetadata();
                mFrequencyInfo.showStatus(R.string.status_tuner_stopped);
                mControls.updateAfUi(null);
                mControls.updateStereoUi(false);
                mControls.updateAudioOutputUi(AudioOutput.HEADPHONES);
                mControls.setPlayingMainPlayButton(false);
                mControls.setEnabledToggleButton(true);
                break;
            }

            case INSTALLING: {
                mFrequencyInfo.showStatus(R.string.status_installing);
                mControls.setEnabledToggleButton(false);
                break;
            }

            case INSTALLED:
            case LAUNCHED: {
                mFrequencyInfo.hideStatus();
                mControls.setEnabledToggleButton(false);
                break;
            }

            case LAUNCHING: {
                mFrequencyInfo.showStatus(R.string.status_launching);
                mControls.setEnabledToggleButton(false);
                break;
            }

            case ROOT_ACCESS_DENIED: {
                mFrequencyInfo.clearMetadata();
                mFrequencyInfo.showStatus(R.string.status_tuner_stopped);
                mControls.setEnabledToggleButton(false);

                Utils.alert(
                        this,
                        R.string.root_required_title,
                        R.string.root_access_denied_message,
                        android.R.string.ok
                );
                break;
            }

            case FATAL_ERROR: {
                mFrequencyInfo.clearMetadata();
                mFrequencyInfo.showStatus(R.string.status_tuner_stopped);
                mControls.setEnabledToggleButton(false);

                Utils.alert(
                        this,
                        R.string.main_error_launching_title,
                        R.string.main_error_launching,
                        android.R.string.ok
                );
                break;
            }

            case ENABLING: {
                mFrequencyInfo.hideStatus();
                mControls.setEnabledToggleButton(false);
                break;
            }

            case DISABLING: {
                mControls.setEnabledToggleButton(false);
                break;
            }

            case ENABLED: {
                mControls.setEnabledUi(true);
                mFrequencyInfo.hideStatus();
                mControls.setEnabledToggleButton(true);
                mControls.setPlayingMainPlayButton(true);
                break;
            }
        }

        mControls.updatePowerButtonProgress(status);
    }
}
