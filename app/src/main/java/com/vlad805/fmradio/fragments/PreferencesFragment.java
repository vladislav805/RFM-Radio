package com.vlad805.fmradio.fragments;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.RippleDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.Spanned;
import android.text.TextWatcher;
import android.text.format.Formatter;
import android.text.style.ForegroundColorSpan;
import android.util.Log;
import android.util.TypedValue;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.TextView;
import android.widget.Toast;

import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.app.ActionBar;
import androidx.appcompat.app.AlertDialog;
import androidx.appcompat.app.AppCompatActivity;
import androidx.appcompat.app.AppCompatDelegate;
import androidx.core.content.ContextCompat;
import androidx.core.content.FileProvider;
import androidx.core.graphics.ColorUtils;
import androidx.core.os.LocaleListCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.preference.EditTextPreference;
import androidx.preference.ListPreference;
import androidx.preference.Preference;
import androidx.preference.PreferenceCategory;
import androidx.preference.PreferenceFragmentCompat;
import androidx.preference.PreferenceGroupAdapter;
import androidx.preference.PreferenceScreen;
import androidx.preference.PreferenceViewHolder;
import androidx.preference.SwitchPreferenceCompat;
import androidx.preference.TwoStatePreference;
import androidx.recyclerview.widget.RecyclerView;

import com.google.android.material.chip.Chip;
import com.google.android.material.chip.ChipGroup;
import com.google.android.material.color.MaterialColors;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.shape.CornerFamily;
import com.google.android.material.shape.MaterialShapeDrawable;
import com.google.android.material.shape.ShapeAppearanceModel;
import com.google.android.material.textfield.TextInputLayout;
import com.google.android.material.transition.MaterialSharedAxis;
import com.vlad805.fmradio.BuildConfig;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.RFMApplication;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.activity.AboutActivity;
import com.vlad805.fmradio.diagnostics.DiagnosticLogCollector;
import com.vlad805.fmradio.diagnostics.DiagnosticLogExporter;
import com.vlad805.fmradio.enums.AppTheme;
import com.vlad805.fmradio.enums.RecordingFormat;
import com.vlad805.fmradio.enums.StereoMode;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.ProgressDialog;
import com.vlad805.fmradio.helper.RecordSchemaHelper;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.preferences.BandUtils;
import com.vlad805.fmradio.preferences.DescriptionPreference;
import com.vlad805.fmradio.preferences.DiagnosticLogPreviewPreference;
import com.vlad805.fmradio.preferences.RecordingPathInfoPreference;
import com.vlad805.fmradio.service.FMService;
import com.vlad805.fmradio.service.audio.AudioSelection;
import com.vlad805.fmradio.service.recording.RecordingEncoding;
import com.vlad805.fmradio.service.recording.RecordingStorage;
import com.vlad805.fmradio.view.TemplateEditText;

import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.net.UnknownHostException;
import java.util.List;
import java.util.Locale;

import static com.vlad805.fmradio.Utils.fetch;

/**
 * vlad805 (c) 2020
 */
public class PreferencesFragment extends PreferenceFragmentCompat implements Preference.OnPreferenceClickListener {
	/** Permission request used when enabling continuous FM capture. */
	private static final String TAG = "rfm/diag";
	private static final int REQUEST_RECORD_AUDIO_FOR_PRE_ROLL = 1001;
	private static final String KEY_ABOUT = "pref_about";
	private static final String APP_VERSION_URL = "https://vladislav805.github.io/RFM-Radio/app_version.json";
	private static final String KEY_INFO_VERSION = "pref_info_version";
	private static final String KEY_DIAGNOSTICS_SAVE = "pref_diagnostics_save";
	private static final String KEY_INFO_DIAGNOSTICS = "pref_info_diagnostics";
	private static final String KEY_DIAGNOSTICS_PREVIEW = "pref_diagnostics_preview";
	private static final long DIAGNOSTICS_POLL_INTERVAL_MS = 500L;
	private static final String KEY_APP_LANGUAGE = "app_language";
	private static final String LANGUAGE_SYSTEM = "system";
	private static final String KEY_RECORDING_PATH_DESCRIPTION = "recording_path_description";
	private static final String KEY_RECORDING_SIZE_ESTIMATE = "recording_size_estimate";
	private static final int PREVIEW_FREQUENCY_KHZ = 103400;

	private final Handler mHandler = new Handler(Looper.getMainLooper());
	private final ActivityResultLauncher<String> mSaveDiagnosticLauncher = registerForActivityResult(
			new ActivityResultContracts.CreateDocument("application/zip"),
			this::onDiagnosticSaveUriSelected
	);
	private ProgressDialog mProgress;
	private ProgressDialog mDiagnosticProgress;
	private boolean mDiagnosticExportInProgress;
	@Nullable
	private String mPendingPreRollValue;
	private int mEstimatedSampleRateHz = 48000;
	private final Runnable mDiagnosticPollRunnable = new Runnable() {
		@Override
		public void run() {
			if (isResumed() && refreshDiagnosticsUi()) {
				mHandler.postDelayed(this, DIAGNOSTICS_POLL_INTERVAL_MS);
			}
		}
	};

	@Override
	public void onCreatePreferences(final Bundle savedInstanceState, final String rootKey) {
		setExitTransition(new MaterialSharedAxis(MaterialSharedAxis.X, true));
		setReenterTransition(new MaterialSharedAxis(MaterialSharedAxis.X, false));
		if (rootKey != null) {
			setEnterTransition(new MaterialSharedAxis(MaterialSharedAxis.X, true));
			setReturnTransition(new MaterialSharedAxis(MaterialSharedAxis.X, false));
		}

		final Context context = requireContext();
		final Storage storage = Storage.get(context);
		final TunerDriver driver = TunerDriverDetector.getTunerDriver(context);

		if (
				driver.hasKnownCapabilities() &&
				!driver.supportsJapanWide() &&
				storage.getRegion() == BandUtils.BAND_JAPAN_WIDE
		) {
			storage.setRegion(BandUtils.BAND_JAPAN_STANDARD);
		}

		setPreferencesFromResource(R.xml.preferences, rootKey);

		configureStereoMode(storage, driver);
		configureBackendCapabilities(driver);
		configureInteractivePreferences(driver);
	}

	@Override
	public void onStart() {
		super.onStart();
		if (getActivity() instanceof AppCompatActivity) {
			final ActionBar ab = ((AppCompatActivity) getActivity()).getSupportActionBar();
			if (ab != null) {
				final CharSequence title = getPreferenceScreen() != null ? getPreferenceScreen().getTitle() : null;
				ab.setTitle(title != null && title.length() > 0 ? title : getString(R.string.pref_activity_title));
			}
		}
	}

	@Override
	public void onResume() {
		super.onResume();

		final ListPreference language = findPreference(KEY_APP_LANGUAGE);

		if (language != null) {
			language.setValue(resolveCurrentLanguageValue(language));
		}

		mHandler.removeCallbacks(mDiagnosticPollRunnable);

		if (refreshDiagnosticsUi()) {
			mHandler.postDelayed(mDiagnosticPollRunnable, DIAGNOSTICS_POLL_INTERVAL_MS);
		}
	}

	@Override
	public void onPause() {
		mHandler.removeCallbacks(mDiagnosticPollRunnable);
		super.onPause();
	}

	@Override
	public void onViewCreated(@NonNull final View view, @Nullable final Bundle savedInstanceState) {
		super.onViewCreated(view, savedInstanceState);

		setDivider(null);
		setDividerHeight(0);

		final RecyclerView listView = getListView();
		listView.setTransitionGroup(true);
		final float density = getResources().getDisplayMetrics().density;
		final int topPad = Math.round(8f * density);
		final int bottomPad = Math.round(16f * density);
		listView.setPadding(listView.getPaddingLeft(), topPad, listView.getPaddingRight(), bottomPad);
		listView.setClipToPadding(false);
		listView.addItemDecoration(new GroupedCardDividerDecoration(requireContext()));
	}

	@NonNull
	@Override
	@SuppressLint("RestrictedApi")
	protected RecyclerView.Adapter onCreateAdapter(@NonNull final PreferenceScreen preferenceScreen) {
		return new GroupedPreferenceAdapter(preferenceScreen);
	}

	private static boolean isCardItem(@Nullable final Preference preference) {
		return preference != null
				&& !(preference instanceof PreferenceCategory)
				&& !(preference instanceof DescriptionPreference);
	}

	@SuppressLint("RestrictedApi")
	private static final class GroupedPreferenceAdapter extends PreferenceGroupAdapter {
		GroupedPreferenceAdapter(@NonNull final PreferenceScreen screen) {
			super(screen);
		}

		@Override
		public void onBindViewHolder(@NonNull final PreferenceViewHolder holder, final int position) {
			super.onBindViewHolder(holder, position);

			final Preference item = getItem(position);
			final View view = holder.itemView;
			final float density = view.getResources().getDisplayMetrics().density;
			final ViewGroup.LayoutParams rawParams = view.getLayoutParams();
			final ViewGroup.MarginLayoutParams params = rawParams instanceof ViewGroup.MarginLayoutParams
					? (ViewGroup.MarginLayoutParams) rawParams
					: null;

			if (!isCardItem(item)) {
				view.setBackground(null);
				if (params != null) {
					params.setMargins(0, 0, 0, 0);
					view.setLayoutParams(params);
				}
				return;
			}

			final boolean prevIsCard = position > 0 && isCardItem(getItem(position - 1));
			final boolean nextIsCard = position + 1 < getItemCount() && isCardItem(getItem(position + 1));

			final float radius = 16f * density;
			final float topRadius = prevIsCard ? 0f : radius;
			final float bottomRadius = nextIsCard ? 0f : radius;

			final ShapeAppearanceModel shape = ShapeAppearanceModel.builder()
					.setTopLeftCorner(CornerFamily.ROUNDED, topRadius)
					.setTopRightCorner(CornerFamily.ROUNDED, topRadius)
					.setBottomLeftCorner(CornerFamily.ROUNDED, bottomRadius)
					.setBottomRightCorner(CornerFamily.ROUNDED, bottomRadius)
					.build();

			final int surfaceColor = MaterialColors.getColor(
					view,
					com.google.android.material.R.attr.colorSurfaceContainer
			);
			final int rippleColor = MaterialColors.getColor(
					view,
					androidx.appcompat.R.attr.colorControlHighlight
			);

			final MaterialShapeDrawable background = new MaterialShapeDrawable(shape);
			background.setFillColor(ColorStateList.valueOf(surfaceColor));

			final MaterialShapeDrawable mask = new MaterialShapeDrawable(shape);
			mask.setFillColor(ColorStateList.valueOf(0xFFFFFFFF));

			view.setBackground(new RippleDrawable(ColorStateList.valueOf(rippleColor), background, mask));

			if (params != null) {
				final int horizontalMargin = Math.round(16f * density);
				final int topMargin = prevIsCard ? 0 : Math.round(4f * density);
				final int bottomMargin = nextIsCard ? 0 : Math.round(8f * density);
				params.setMargins(horizontalMargin, topMargin, horizontalMargin, bottomMargin);
				view.setLayoutParams(params);
			}
		}
	}

	@SuppressLint("RestrictedApi")
	private static final class GroupedCardDividerDecoration extends RecyclerView.ItemDecoration {
		private final Paint mPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
		private final float mHeightPx;

		GroupedCardDividerDecoration(@NonNull final Context context) {
			final float density = context.getResources().getDisplayMetrics().density;
			mHeightPx = Math.max(1f, density);
			final int outlineColor = MaterialColors.getColor(
					context,
					com.google.android.material.R.attr.colorOutlineVariant,
					0x33888888
			);
			mPaint.setColor(ColorUtils.setAlphaComponent(outlineColor, 0x66));
		}

		@Override
		public void onDrawOver(
				@NonNull final Canvas canvas,
				@NonNull final RecyclerView parent,
				@NonNull final RecyclerView.State state
		) {
			final RecyclerView.Adapter<?> rawAdapter = parent.getAdapter();
			if (!(rawAdapter instanceof PreferenceGroupAdapter)) {
				return;
			}
			final PreferenceGroupAdapter adapter = (PreferenceGroupAdapter) rawAdapter;

			final int childCount = parent.getChildCount();
			for (int i = 0; i < childCount; i++) {
				final View child = parent.getChildAt(i);
				final int position = parent.getChildAdapterPosition(child);
				if (position == RecyclerView.NO_POSITION || position + 1 >= adapter.getItemCount()) {
					continue;
				}
				if (!isCardItem(adapter.getItem(position)) || !isCardItem(adapter.getItem(position + 1))) {
					continue;
				}

				final float left = child.getLeft();
				final float right = child.getRight();
				final float bottom = child.getBottom() + child.getTranslationY();
				canvas.drawRect(left, bottom - mHeightPx, right, bottom, mPaint);
			}
		}
	}

	@Override
	public void onDisplayPreferenceDialog(@NonNull final Preference preference) {
		if (preference instanceof ListPreference) {
			final ListPreference listPref = (ListPreference) preference;
			final CharSequence[] entries = listPref.getEntries();
			final CharSequence[] entryValues = listPref.getEntryValues();
			final int checkedIndex = listPref.findIndexOfValue(listPref.getValue());

			new MaterialAlertDialogBuilder(requireContext())
					.setTitle(listPref.getDialogTitle() != null ? listPref.getDialogTitle() : listPref.getTitle())
					.setSingleChoiceItems(entries, checkedIndex, (dialog, which) -> {
						if (which >= 0 && entryValues != null && which < entryValues.length) {
							final String value = entryValues[which].toString();
							if (listPref.callChangeListener(value)) {
								listPref.setValue(value);
							}
						}
						dialog.dismiss();
					})
					.setNegativeButton(android.R.string.cancel, null)
					.show();
			return;
		}

		if (preference instanceof EditTextPreference) {
			final EditTextPreference editPref = (EditTextPreference) preference;
			final String key = editPref.getKey();
			final boolean isRecordingDirectory = Storage.Key.RECORDING_DIRECTORY.equals(key);
			final boolean isRecordingFilename = Storage.Key.RECORDING_FILENAME.equals(key);
			final boolean isRecordingTemplate = isRecordingDirectory || isRecordingFilename;

			final View content = LayoutInflater.from(requireContext()).inflate(R.layout.pref_dialog_edittext, null);
			final TextView messageView = content.findViewById(R.id.pref_dialog_message);
			final TextInputLayout inputLayout = content.findViewById(R.id.pref_dialog_input_layout);
			final TemplateEditText editText = content.findViewById(R.id.pref_dialog_edit);
			final View tokenScroll = content.findViewById(R.id.pref_dialog_tokens_scroll);
			final ChipGroup tokenGroup = content.findViewById(R.id.pref_dialog_tokens);

			if (editPref.getDialogMessage() != null) {
				messageView.setText(editPref.getDialogMessage());
				messageView.setVisibility(View.VISIBLE);
			}

			if (isRecordingTemplate) {
				final float density = getResources().getDisplayMetrics().density;
				editText.setSingleLine(false);
				editText.setHorizontallyScrolling(false);
				editText.setMaxLines(4);
				editText.setLineSpacing(6f * density, 1f);
				editText.setInputType(
						InputType.TYPE_CLASS_TEXT
								| InputType.TYPE_TEXT_FLAG_MULTI_LINE
								| InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
				);
				editText.setFilters(new InputFilter[]{
						(source, start, end, dest, dstart, dend) -> {
							for (int i = start; i < end; i++) {
								final char c = source.charAt(i);

								if (c == '\n' || c == '\r') {
									return source.subSequence(start, end).toString().replace("\r", "").replace("\n", "");
								}
							}

							return null;
						}
				});

				tokenScroll.setVisibility(View.VISIBLE);
				populateTemplateTokenChips(tokenGroup, editText, isRecordingFilename);
			} else {
				editText.setInputType(InputType.TYPE_CLASS_TEXT);
			}

			if (editPref.getText() != null) {
				editText.setText(editPref.getText());
				editText.setSelection(editPref.getText().length());
			}

			editText.requestFocus();

			final AlertDialog dialog = new MaterialAlertDialogBuilder(requireContext())
					.setTitle(editPref.getDialogTitle() != null ? editPref.getDialogTitle() : editPref.getTitle())
					.setView(content)
					.setNegativeButton(android.R.string.cancel, null)
					.setPositiveButton(android.R.string.ok, null)
					.create();

			final Window window = dialog.getWindow();

			if (window != null) {
				window.setSoftInputMode(
						WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE
								| WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
				);
			}

			dialog.setOnShowListener(d -> {
				final Button okButton = dialog.getButton(AlertDialog.BUTTON_POSITIVE);
				final int validColor = MaterialColors.getColor(
						editText,
						androidx.appcompat.R.attr.colorPrimary
				);
				final int errorColor = MaterialColors.getColor(
						editText,
						androidx.appcompat.R.attr.colorError
				);
				editText.setTemplateHighlightColors(validColor, errorColor);

				final Runnable validate = () -> {
					if (!isRecordingTemplate) {
						return;
					}

					final Editable editable = editText.getText();
					final String current = editable != null ? editable.toString() : "";
					final List<RecordSchemaHelper.TemplateToken> tokens = RecordSchemaHelper.parseTokens(current);

					if (editable != null) {
						applyPlaceholderSpans(editable, tokens, validColor, errorColor);
					}

					editText.setTemplateTokens(tokens);

					final String error = validateRecordingTemplate(current, isRecordingFilename);
					inputLayout.setError(error);
					okButton.setEnabled(error == null);
				};

				if (isRecordingTemplate) {
					editText.addTextChangedListener(new TextWatcher() {
						@Override
						public void beforeTextChanged(final CharSequence s, final int start, final int count, final int after) {}

						@Override
						public void onTextChanged(final CharSequence s, final int start, final int before, final int count) {}

						@Override
						public void afterTextChanged(final Editable s) {
							validate.run();
						}
					});
					validate.run();
				}

				okButton.setOnClickListener(v -> {
					final String raw = editText.getText() != null ? editText.getText().toString() : "";
					final String value = isRecordingTemplate ? raw.trim() : raw;

					if (isRecordingTemplate) {
						final String error = validateRecordingTemplate(value, isRecordingFilename);

						if (error != null) {
							inputLayout.setError(error);
							okButton.setEnabled(false);
							return;
						}
					}

					if (editPref.callChangeListener(value)) {
						editPref.setText(value);
					}

					dialog.dismiss();
				});

				if (window != null) {
					WindowCompat.getInsetsController(window, editText).show(WindowInsetsCompat.Type.ime());
				}
			});

			dialog.show();
			return;
		}

		super.onDisplayPreferenceDialog(preference);
	}

	private void populateTemplateTokenChips(
			@NonNull final ChipGroup group,
			@NonNull final TemplateEditText editText,
			final boolean isFilename
	) {
		final Context context = group.getContext();
		final float density = context.getResources().getDisplayMetrics().density;
		final int bgColor = MaterialColors.getColor(
				group,
				com.google.android.material.R.attr.colorSecondaryContainer
		);
		final int textColor = MaterialColors.getColor(
				group,
				com.google.android.material.R.attr.colorOnSecondaryContainer
		);
		final String[] tokens = isFilename
				? RecordSchemaHelper.FILENAME_PLACEHOLDERS
				: RecordSchemaHelper.DIRECTORY_PLACEHOLDERS;

		group.removeAllViews();

		for (final String token : tokens) {
			final Chip chip = new Chip(context);
			chip.setText(token);
			chip.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
			chip.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f);
			chip.setTextColor(textColor);
			chip.setChipBackgroundColor(ColorStateList.valueOf(bgColor));
			chip.setChipStrokeWidth(0f);
			chip.setChipCornerRadius(6f * density);
			chip.setEnsureMinTouchTargetSize(false);
			chip.setChipMinHeight(28f * density);
			chip.setChipStartPadding(6f * density);
			chip.setChipEndPadding(6f * density);
			chip.setTextStartPadding(2f * density);
			chip.setTextEndPadding(2f * density);
			chip.setOnClickListener(v -> {
				final Editable editable = editText.getText();

				if (editable == null) {
					return;
				}

				final int start = Math.max(0, editText.getSelectionStart());
				final int end = Math.max(0, editText.getSelectionEnd());
				editable.replace(Math.min(start, end), Math.max(start, end), token);
			});
			group.addView(chip);
		}
	}

	@Nullable
	private String validateRecordingTemplate(@NonNull final String value, final boolean isFilename) {
		final String invalidPlaceholder = RecordSchemaHelper.findInvalidPlaceholder(value);

		if (invalidPlaceholder != null) {
			return getString(R.string.pref_recording_error_invalid_placeholder, invalidPlaceholder);
		}

		final boolean valid = isFilename
				? RecordingStorage.isValidFilenameTemplate(value)
				: RecordingStorage.isValidDirectoryTemplate(value);

		if (!valid) {
			return getString(R.string.pref_recording_preview_invalid);
		}

		return null;
	}

	private static final class PlaceholderSpan extends ForegroundColorSpan {
		PlaceholderSpan(final int color) {
			super(color);
		}
	}

	private static void applyPlaceholderSpans(
			@NonNull final Editable editable,
			@NonNull final List<RecordSchemaHelper.TemplateToken> tokens,
			final int validColor,
			final int errorColor
	) {
		for (final PlaceholderSpan existing : editable.getSpans(0, editable.length(), PlaceholderSpan.class)) {
			editable.removeSpan(existing);
		}

		for (final RecordSchemaHelper.TemplateToken token : tokens) {
			final int color = token.valid ? validColor : errorColor;
			editable.setSpan(new PlaceholderSpan(color), token.start, token.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
		}
	}

	private void configureStereoMode(final Storage storage, final TunerDriver driver) {
		final ListPreference stereo = findPreference(Storage.Key.TUNER_STEREO_MODE);

		if (stereo == null) {
			return;
		}

		final String auto = getString(R.string.pref_stereo_auto);
		final String mono = getString(R.string.pref_stereo_mono);
		final String prefer = getString(R.string.pref_stereo_prefer);

		if (driver.supportsPreferStereo()) {
			stereo.setEntries(new String[]{auto, prefer, mono});
			stereo.setEntryValues(
					new String[]{
							StereoMode.AUTO.getPreferenceValue(),
							StereoMode.PREFER_STEREO.getPreferenceValue(),
							StereoMode.MONO.getPreferenceValue()
					}
			);
		} else {
			stereo.setEntries(new String[]{auto, mono});
			stereo.setEntryValues(new String[]{StereoMode.AUTO.getPreferenceValue(), StereoMode.MONO.getPreferenceValue()});
		}

		// The displayed fallback must never overwrite a saved choice on another backend.
		stereo.setValue(storage.getStereoMode().effectiveFor(driver).getPreferenceValue());
		stereo.setSummaryProvider(
				pref -> StereoMode.PREFER_STEREO.getPreferenceValue().equals(stereo.getValue())
						? prefer + "\n" + getString(R.string.pref_stereo_prefer_description)
						: stereo.getEntry()
		);
		stereo.setOnPreferenceChangeListener((pref, value) -> {
			storage.setStereoMode(StereoMode.fromPreferenceValue((String) value));
			return true;
		});
	}

	private void configureBackendCapabilities(final TunerDriver driver) {
		if (!driver.hasKnownCapabilities()) {
			return;
		}

		if (!driver.supportsJapanWide()) {
			final ListPreference region = findPreference(Storage.Key.TUNER_REGION);
			if (region != null) {
				region.setEntries(R.array.pref_tuner_region_entries_narrow_japan);
				region.setEntryValues(R.array.pref_tuner_region_values_narrow_japan);
				if (String.valueOf(BandUtils.BAND_JAPAN_WIDE).equals(region.getValue())) {
					region.setValue(String.valueOf(BandUtils.BAND_JAPAN_STANDARD));
				}
			}
		}

		if (!driver.supportsSoftMute()) {
			disableUnsupportedPreference(findPreference(Storage.Key.TUNER_SOFT_MUTE));
		}

		if (!driver.supportsNotchFilter()) {
			disableUnsupportedPreference(findPreference(Storage.Key.TUNER_NOTCH_FILTER));
		}

		if (!driver.supportsAntenna()) {
			disableUnsupportedPreference(findPreference(Storage.Key.TUNER_ANTENNA));
		}

		if (!driver.supportsAutoAf()) {
			disableUnsupportedPreference(findPreference(Storage.Key.RDS_AUTO_AF));
			disableUnsupportedPreference(findPreference(Storage.Key.RECORDING_DISABLE_AUTO_AF));
		}

		if (!driver.supportsClockTime()) {
			final Preference ctDisplay = findPreference(Storage.Key.RDS_CT_DISPLAY);

			if (ctDisplay != null) {
				ctDisplay.setVisible(false);
			}
		}
	}

	private void configureInteractivePreferences(final TunerDriver driver) {
		final RecordingPathInfoPreference recordingPathInfo = findPreference(KEY_RECORDING_PATH_DESCRIPTION);
		final EditTextPreference recordingDirectory = findPreference(Storage.Key.RECORDING_DIRECTORY);
		final EditTextPreference recordingFilename = findPreference(Storage.Key.RECORDING_FILENAME);
		final ListPreference recordingFormat = findPreference(Storage.Key.RECORDING_FORMAT);
		final ListPreference recordingBitrateMp3 = findPreference(Storage.Key.RECORDING_BITRATE_MP3);
		final ListPreference recordingBitrateOpus = findPreference(Storage.Key.RECORDING_BITRATE_OPUS);
		final ListPreference recordingChannels = findPreference(Storage.Key.RECORDING_CHANNELS);
		final DescriptionPreference recordingSizeEstimate = findPreference(KEY_RECORDING_SIZE_ESTIMATE);
		final int estimatedSampleRateHz = AudioSelection.resolve(driver).pcmFormat().sampleRateHz();
		mEstimatedSampleRateHz = estimatedSampleRateHz;

		for (final EditTextPreference textPref : new EditTextPreference[]{recordingDirectory, recordingFilename}) {
			if (textPref != null) {
				textPref.setOnBindEditTextListener(editText -> editText.setInputType(InputType.TYPE_CLASS_TEXT));
			}
		}

		updateRecordingEncodingUi(
				recordingBitrateMp3,
				recordingBitrateOpus,
				recordingSizeEstimate,
				null,
				null,
				null,
				null,
				estimatedSampleRateHz
		);

		if (recordingPathInfo != null) {
			updateRecordingPathPreview(recordingPathInfo, null, null, null);
		}

		if (recordingDirectory != null && recordingPathInfo != null) {
			recordingDirectory.setOnPreferenceChangeListener((preference, newValue) -> {
				updateRecordingPathPreview(
						recordingPathInfo,
						newValue instanceof String ? (String) newValue : null,
						null,
						null
				);
				return true;
			});
		}

		if (recordingFilename != null && recordingPathInfo != null) {
			recordingFilename.setOnPreferenceChangeListener((preference, newValue) -> {
				updateRecordingPathPreview(
						recordingPathInfo,
						null,
						newValue instanceof String ? (String) newValue : null,
						null
				);
				return true;
			});
		}

		if (recordingFormat != null) {
			recordingFormat.setOnPreferenceChangeListener((preference, newValue) -> {
				final RecordingFormat nextFormat = newValue instanceof String
						? RecordingFormat.fromPreferenceValue((String) newValue)
						: null;

				if (recordingPathInfo != null) {
					updateRecordingPathPreview(recordingPathInfo, null, null, nextFormat);
				}

				updateRecordingEncodingUi(
						recordingBitrateMp3,
						recordingBitrateOpus,
						recordingSizeEstimate,
						nextFormat,
						null,
						null,
						null,
						estimatedSampleRateHz
				);
				return true;
			});
		}

		if (recordingBitrateMp3 != null) {
			recordingBitrateMp3.setOnPreferenceChangeListener((preference, newValue) -> {
				final Integer bitrate = parsePositiveInt(newValue);
				updateRecordingEncodingUi(
						recordingBitrateMp3,
						recordingBitrateOpus,
						recordingSizeEstimate,
						null,
						bitrate,
						null,
						null,
						estimatedSampleRateHz
				);
				return true;
			});
		}

		if (recordingBitrateOpus != null) {
			recordingBitrateOpus.setOnPreferenceChangeListener((preference, newValue) -> {
				final Integer bitrate = parsePositiveInt(newValue);
				updateRecordingEncodingUi(
						recordingBitrateMp3,
						recordingBitrateOpus,
						recordingSizeEstimate,
						null,
						null,
						bitrate,
						null,
						estimatedSampleRateHz
				);
				return true;
			});
		}

		if (recordingChannels != null) {
			recordingChannels.setOnPreferenceChangeListener((preference, newValue) -> {
				final Integer channels = parsePositiveInt(newValue);
				updateRecordingEncodingUi(
						recordingBitrateMp3,
						recordingBitrateOpus,
						recordingSizeEstimate,
						null,
						null,
						null,
						channels,
						estimatedSampleRateHz
				);
				return true;
			});
		}

		final ListPreference preRoll = findPreference(Storage.Key.RECORDING_PRE_ROLL_SECONDS);

		if (preRoll != null) {
			configurePreRollEntries(preRoll, estimatedSampleRateHz);
			updatePreRollSummary(preRoll, null);
			preRoll.setOnPreferenceChangeListener((preference, newValue) -> {
				final String value = newValue instanceof String ? (String) newValue : "0";
				final int seconds = parseNonNegativeInt(value);

				if (seconds <= 0) {
					updatePreRollSummary(preRoll, value);
					return true;
				}

				final boolean alreadyEnabled = Storage.get(requireContext()).getRecordingPreRollSeconds() > 0;
				final boolean hasMicPermission = ContextCompat.checkSelfPermission(
						requireContext(),
						Manifest.permission.RECORD_AUDIO
				) == PackageManager.PERMISSION_GRANTED;

				if (alreadyEnabled && hasMicPermission) {
					updatePreRollSummary(preRoll, value);
					return true;
				}

				new MaterialAlertDialogBuilder(requireContext())
						.setTitle(R.string.pref_recording_save_past_warning_title)
						.setMessage(R.string.pref_recording_save_past_warning_message)
						.setNegativeButton(android.R.string.cancel, null)
						.setPositiveButton(android.R.string.ok, (dialog, which) -> enablePreRoll(preRoll, value))
						.show();
				return false;
			});
		}

		final Preference theme = findPreference(Storage.Key.APP_THEME);
		if (theme != null) {
			theme.setOnPreferenceChangeListener((preference, newValue) -> {
				final String raw = newValue instanceof String ? (String) newValue : null;
				RFMApplication.applyTheme(AppTheme.fromPreferenceValue(raw));
				return true;
			});
		}

		final ListPreference language = findPreference(KEY_APP_LANGUAGE);

		if (language != null) {
			language.setValue(resolveCurrentLanguageValue(language));
			language.setOnPreferenceChangeListener((preference, newValue) -> {
				final String raw = newValue instanceof String ? (String) newValue : LANGUAGE_SYSTEM;
				final LocaleListCompat target = LANGUAGE_SYSTEM.equals(raw)
						? LocaleListCompat.getEmptyLocaleList()
						: LocaleListCompat.forLanguageTags(raw);

				AppCompatDelegate.setApplicationLocales(target);

				return true;
			});
		}

		final Preference about = findPreference(KEY_ABOUT);
		if (about != null) {
			about.setOnPreferenceClickListener(this);
		}

		final Preference version = findPreference(KEY_INFO_VERSION);
		if (version != null) {
			version.setSummary(String.format(
					Locale.ENGLISH,
					"v%s (build %d / %s)",
					BuildConfig.VERSION_NAME,
					BuildConfig.VERSION_CODE,
					BuildConfig.BUILD_TYPE
			));
			version.setOnPreferenceClickListener(this);
		}

		final Preference diagnosticsSave = findPreference(KEY_DIAGNOSTICS_SAVE);
		final Preference diagnosticsShare = findPreference(KEY_INFO_DIAGNOSTICS);
		final DiagnosticLogPreviewPreference diagnosticsPreview = findPreference(KEY_DIAGNOSTICS_PREVIEW);
		final SwitchPreferenceCompat diagnosticsLogging = findPreference(Storage.Key.DIAGNOSTICS_LOGGING);
		final boolean loggingEnabled = Storage.get(requireContext()).isDiagnosticLoggingEnabled();

		if (diagnosticsSave != null) {
			diagnosticsSave.setVisible(loggingEnabled);
			diagnosticsSave.setOnPreferenceClickListener(this);
		}

		if (diagnosticsShare != null) {
			diagnosticsShare.setVisible(loggingEnabled);
			diagnosticsShare.setOnPreferenceClickListener(this);
		}

		if (diagnosticsPreview != null) {
			diagnosticsPreview.setVisible(loggingEnabled);
		}

		if (diagnosticsLogging != null) {
			refreshDiagnosticsUi();
			diagnosticsLogging.setOnPreferenceChangeListener((preference, newValue) -> {
				final boolean enabled = (boolean) newValue;

				if (diagnosticsSave != null) {
					diagnosticsSave.setVisible(enabled);
				}

				if (diagnosticsShare != null) {
					diagnosticsShare.setVisible(enabled);
				}

				if (diagnosticsPreview != null) {
					diagnosticsPreview.setVisible(enabled);
				}

				mHandler.removeCallbacks(mDiagnosticPollRunnable);

				if (enabled) {
					mHandler.post(mDiagnosticPollRunnable);
				} else {
					diagnosticsLogging.setSummaryOn(R.string.pref_diagnostics_logging_on);

					if (diagnosticsPreview != null) {
						diagnosticsPreview.setLogText(null);
					}
				}

				return true;
			});
		}
	}

	private boolean refreshDiagnosticsUi() {
		final Context context = getContext();
		final SwitchPreferenceCompat diagnosticsLogging = findPreference(Storage.Key.DIAGNOSTICS_LOGGING);
		final DiagnosticLogPreviewPreference preview = findPreference(KEY_DIAGNOSTICS_PREVIEW);

		if (context == null || (diagnosticsLogging == null && preview == null)) {
			return false;
		}

		final DiagnosticLogCollector collector = FMService.getActiveDiagnosticCollector();

		if (diagnosticsLogging != null) {
			final int bufferedBytes = collector != null ? collector.getBufferedBytes() : 0;

			if (bufferedBytes > 0) {
				final String size = Formatter.formatShortFileSize(context, bufferedBytes);
				diagnosticsLogging.setSummaryOn(getString(R.string.pref_diagnostics_logging_on_buffered, size));
			} else {
				diagnosticsLogging.setSummaryOn(R.string.pref_diagnostics_logging_on);
			}
		}

		if (preview == null || !preview.isVisible()) {
			return false;
		}

		preview.setLogText(collector != null ? collector.getRecentPreviewText() : null);
		return true;
	}

	@Override
	public void onDestroyView() {
		mHandler.removeCallbacks(mDiagnosticPollRunnable);

		if (mDiagnosticProgress != null) {
			mDiagnosticProgress.hide();
			mDiagnosticProgress = null;
		}

		if (mProgress != null) {
			mProgress.hide();
			mProgress = null;
		}

		super.onDestroyView();
	}

	@Nullable
	private static Integer parsePositiveInt(@Nullable final Object rawValue) {
		if (!(rawValue instanceof String)) {
			return null;
		}

		try {
			final int parsed = Integer.parseInt(((String) rawValue).trim());
			return parsed > 0 ? parsed : null;
		} catch (final NumberFormatException ignored) {
			return null;
		}
	}

	private void updateRecordingEncodingUi(
			@Nullable final ListPreference mp3BitratePref,
			@Nullable final ListPreference opusBitratePref,
			@Nullable final DescriptionPreference sizeEstimatePref,
			@Nullable final RecordingFormat overrideFormat,
			@Nullable final Integer overrideMp3Bitrate,
			@Nullable final Integer overrideOpusBitrate,
			@Nullable final Integer overrideChannels,
			final int sampleRateHz
	) {
		final Context context = getContext();

		if (context == null) {
			return;
		}

		final Storage storage = Storage.get(context);
		final RecordingFormat format = overrideFormat != null ? overrideFormat : storage.getRecordingFormat();

		if (mp3BitratePref != null) {
			mp3BitratePref.setVisible(format == RecordingFormat.MP3);
		}

		if (opusBitratePref != null) {
			opusBitratePref.setVisible(format == RecordingFormat.OPUS);
		}

		if (sizeEstimatePref == null) {
			return;
		}

		final int bitrateKbps;

		switch (format) {
			case MP3:
				bitrateKbps = overrideMp3Bitrate != null ? overrideMp3Bitrate : storage.getRecordingMp3BitrateKbps();
				break;

			case OPUS:
				bitrateKbps = overrideOpusBitrate != null ? overrideOpusBitrate : storage.getRecordingOpusBitrateKbps();
				break;

			case WAV:
			default:
				bitrateKbps = 0;
				break;
		}

		final int channels = overrideChannels != null ? overrideChannels : storage.getRecordingChannels();
		final long bytesPerMinute = RecordingEncoding.estimateBytesPerMinute(format, bitrateKbps, channels, sampleRateHz);
		final String formattedSize = Formatter.formatShortFileSize(context, bytesPerMinute);
		sizeEstimatePref.setSummary(getString(R.string.pref_recording_size_estimate, formattedSize));
	}

	private void updateRecordingPathPreview(
			@NonNull final RecordingPathInfoPreference infoPref,
			@Nullable final String overrideDirectory,
			@Nullable final String overrideFilename,
			@Nullable final RecordingFormat overrideFormat
	) {
		final Storage storage = Storage.get(requireContext());
		final String dir = overrideDirectory != null ? overrideDirectory : storage.getRecordingDirectory();
		final String file = overrideFilename != null ? overrideFilename : storage.getRecordingFilename();
		final RecordingFormat format = overrideFormat != null ? overrideFormat : storage.getRecordingFormat();
		final boolean is50Khz = storage.getSpacing() == BandUtils.SPACING_50kHz;
		infoPref.setPreviewPath(
				RecordingStorage.formatDisplayPathPreview(dir, file, PREVIEW_FREQUENCY_KHZ, is50Khz, "D210", format)
		);
	}

	private static String resolveCurrentLanguageValue(@NonNull final ListPreference preference) {
		final LocaleListCompat locales = AppCompatDelegate.getApplicationLocales();
		if (locales.isEmpty()) {
			return LANGUAGE_SYSTEM;
		}

		final Locale primary = locales.get(0);
		if (primary == null) {
			return LANGUAGE_SYSTEM;
		}

		final String tag = primary.getLanguage();
		final CharSequence[] values = preference.getEntryValues();

		if (values != null) {
			for (final CharSequence entry : values) {
				if (tag.equalsIgnoreCase(entry.toString())) {
					return entry.toString();
				}
			}
		}

		return LANGUAGE_SYSTEM;
	}

	private void disableUnsupportedPreference(@Nullable final Preference preference) {
		if (preference == null) {
			return;
		}
		preference.setEnabled(false);
		if (preference instanceof TwoStatePreference) {
			final TwoStatePreference twoState = (TwoStatePreference) preference;
			twoState.setSummaryOn(R.string.pref_not_supported_by_device);
			twoState.setSummaryOff(R.string.pref_not_supported_by_device);
		} else {
			preference.setSummaryProvider(null);
			preference.setSummary(R.string.pref_not_supported_by_device);
		}
	}

	private static int parseNonNegativeInt(@Nullable final String rawValue) {
		if (rawValue == null) {
			return 0;
		}

		try {
			return Math.max(0, Integer.parseInt(rawValue.trim()));
		} catch (final NumberFormatException ignored) {
			return 0;
		}
	}

	private void configurePreRollEntries(@NonNull final ListPreference preference, final int sampleRateHz) {
		final Context context = getContext();

		if (context == null) {
			return;
		}

		final CharSequence[] baseEntries = getResources().getTextArray(R.array.pref_recording_pre_roll_entries);
		final CharSequence[] values = getResources().getTextArray(R.array.pref_recording_pre_roll_values);
		final CharSequence[] formattedEntries = new CharSequence[baseEntries.length];

		for (int i = 0; i < baseEntries.length; i++) {
			final int seconds = i < values.length ? parseNonNegativeInt(values[i].toString()) : 0;

			if (seconds > 0) {
				final long ramBytes = RecordingEncoding.estimatePreRollRamBytes(seconds, sampleRateHz);
				final String formattedRam = Formatter.formatShortFileSize(context, ramBytes);
				formattedEntries[i] = getString(
						R.string.pref_recording_pre_roll_summary_on,
						baseEntries[i],
						formattedRam
				);
			} else {
				formattedEntries[i] = baseEntries[i];
			}
		}

		preference.setEntries(formattedEntries);
	}

	private void updatePreRollSummary(@NonNull final ListPreference preference, @Nullable final String overrideValue) {
		final String value = overrideValue != null ? overrideValue : preference.getValue();
		final int index = preference.findIndexOfValue(value);
		final CharSequence[] entries = preference.getEntries();

		if (index >= 0 && entries != null && index < entries.length) {
			preference.setSummary(entries[index]);
		} else {
			preference.setSummary(R.string.pref_recording_pre_roll_off);
		}
	}

	/** Requests microphone access before enabling persistent pre-roll capture. */
	private void enablePreRoll(@NonNull final ListPreference preference, @NonNull final String value) {
		mPendingPreRollValue = value;

		if (ContextCompat.checkSelfPermission(requireContext(), Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
			applyPreRollValue(preference, value);
			return;
		}

		requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, REQUEST_RECORD_AUDIO_FOR_PRE_ROLL);
	}

	/** Persists the selected pre-roll duration and refreshes its summary. */
	private void applyPreRollValue(@NonNull final ListPreference preference, @NonNull final String value) {
		mPendingPreRollValue = null;
		preference.setValue(value);
		updatePreRollSummary(preference, value);
	}

	@Override
	public void onRequestPermissionsResult(
			final int requestCode,
			@NonNull final String[] permissions,
			@NonNull final int[] grantResults
	) {
		if (requestCode == REQUEST_RECORD_AUDIO_FOR_PRE_ROLL) {
			final ListPreference preference = findPreference(Storage.Key.RECORDING_PRE_ROLL_SECONDS);
			final String pendingValue = mPendingPreRollValue;
			mPendingPreRollValue = null;

			if (
					grantResults.length > 0 &&
					grantResults[0] == PackageManager.PERMISSION_GRANTED &&
					preference != null &&
					pendingValue != null
			) {
				configurePreRollEntries(preference, mEstimatedSampleRateHz);
				applyPreRollValue(preference, pendingValue);
			} else {
				Toast.makeText(requireContext(), R.string.record_permissions_required, Toast.LENGTH_LONG).show();
			}

			return;
		}

		super.onRequestPermissionsResult(requestCode, permissions, grantResults);
	}

	@Override
	public boolean onPreferenceClick(@NonNull final Preference preference) {
		final String key = preference.getKey();

		if (key == null) {
			return false;
		}

		switch (key) {
			case KEY_ABOUT:
				startActivity(new Intent(requireContext(), AboutActivity.class));
				return true;

			case KEY_INFO_VERSION:
				checkVersion();
				return true;

			case KEY_DIAGNOSTICS_SAVE:
				if (!mDiagnosticExportInProgress) {
					mSaveDiagnosticLauncher.launch(DiagnosticLogExporter.defaultArchiveName());
				}

				return true;

			case KEY_INFO_DIAGNOSTICS:
				exportDiagnosticLogs();
				return true;

			default:
				return false;
		}
	}

	private void onDiagnosticSaveUriSelected(@Nullable final Uri uri) {
		if (uri == null || mDiagnosticExportInProgress) {
			return;
		}

		final Context context = getContext();

		if (context == null) {
			return;
		}

		mDiagnosticExportInProgress = true;
		mDiagnosticProgress = ProgressDialog.create(context)
				.text(R.string.pref_info_diagnostics_progress)
				.show();

		final Context appContext = context.getApplicationContext();
		final DiagnosticLogCollector collector = FMService.getActiveDiagnosticCollector();

		final Thread saver = new Thread(() -> {
			try (OutputStream output = appContext.getContentResolver().openOutputStream(uri, "w")) {
				if (output == null) {
					throw new IOException("Cannot open destination document");
				}

				DiagnosticLogExporter.exportArchiveToStream(appContext, collector, output);
				mHandler.post(this::onDiagnosticArchiveSaved);
			} catch (final IOException | SecurityException e) {
				Log.e(TAG, "Failed to save diagnostic logs", e);
				mHandler.post(this::onDiagnosticExportFailed);
			}
		}, "DiagnosticLogSave");
		saver.setDaemon(true);
		saver.start();
	}

	private void onDiagnosticArchiveSaved() {
		mDiagnosticExportInProgress = false;

		if (mDiagnosticProgress != null) {
			mDiagnosticProgress.hide();
			mDiagnosticProgress = null;
		}

		final Context context = getContext();

		if (!isAdded() || context == null) {
			return;
		}

		Toast.makeText(context, R.string.pref_diagnostics_saved, Toast.LENGTH_LONG).show();
	}

	private void exportDiagnosticLogs() {
		if (mDiagnosticExportInProgress) {
			return;
		}

		final Context context = getContext();

		if (context == null) {
			return;
		}

		mDiagnosticExportInProgress = true;
		mDiagnosticProgress = ProgressDialog.create(context)
				.text(R.string.pref_info_diagnostics_progress)
				.show();

		final Context appContext = context.getApplicationContext();
		final DiagnosticLogCollector collector = FMService.getActiveDiagnosticCollector();

		final Thread exporter = new Thread(() -> {
			try {
				final File archive = DiagnosticLogExporter.exportArchive(appContext, collector);
				mHandler.post(() -> onDiagnosticArchiveReady(archive));
			} catch (final IOException | SecurityException e) {
				Log.e(TAG, "Failed to export diagnostic logs", e);
				mHandler.post(this::onDiagnosticExportFailed);
			}
		}, "DiagnosticLogExport");
		exporter.setDaemon(true);
		exporter.start();
	}

	private void onDiagnosticArchiveReady(@NonNull final File archive) {
		mDiagnosticExportInProgress = false;

		if (mDiagnosticProgress != null) {
			mDiagnosticProgress.hide();
			mDiagnosticProgress = null;
		}

		final Context context = getContext();

		if (!isAdded() || context == null) {
			return;
		}

		try {
			final Uri uri = FileProvider.getUriForFile(
					context,
					BuildConfig.APPLICATION_ID + ".fileprovider",
					archive
			);
			final Intent shareIntent = new Intent(Intent.ACTION_SEND);
			shareIntent.setType("application/zip");
			shareIntent.putExtra(Intent.EXTRA_STREAM, uri);
			shareIntent.putExtra(Intent.EXTRA_SUBJECT, archive.getName());
			shareIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
			shareIntent.setClipData(ClipData.newRawUri(archive.getName(), uri));
			startActivity(Intent.createChooser(shareIntent, getString(R.string.pref_info_diagnostics_share)));
		} catch (final RuntimeException e) {
			Log.e(TAG, "Failed to share diagnostic archive", e);
			Toast.makeText(context, R.string.pref_info_diagnostics_error, Toast.LENGTH_LONG).show();
		}
	}

	private void onDiagnosticExportFailed() {
		mDiagnosticExportInProgress = false;

		if (mDiagnosticProgress != null) {
			mDiagnosticProgress.hide();
			mDiagnosticProgress = null;
		}

		final Context context = getContext();

		if (!isAdded() || context == null) {
			return;
		}

		Toast.makeText(context, R.string.pref_info_diagnostics_error, Toast.LENGTH_LONG).show();
	}

	private void checkVersion() {
		final Context ctx = requireContext();
		final ProgressDialog progress = ProgressDialog.create(ctx).text(R.string.pref_version_check_progress).show();
		mProgress = progress;
		fetch(APP_VERSION_URL, mHandler, new Utils.FetchCallback() {
			@Override
			public void onSuccess(final JSONObject json) {
				if (!isAdded() || mProgress != progress) {
					return;
				}

				progress.hide();
				final JSONObject latest = json.optJSONObject("latest");
				if (
						latest == null ||
						latest.optInt("build") <= 0 ||
						latest.optString("version").isEmpty() ||
						latest.optString("url").isEmpty()
				) {
					Toast.makeText(
							ctx,
							getString(
									R.string.pref_version_check_error,
									getString(R.string.pref_version_check_invalid_response)
							),
							Toast.LENGTH_LONG
					).show();
					return;
				}

				final boolean isFresh = latest.optInt("build") <= BuildConfig.VERSION_CODE;

				final String title;
				final String content;

				if (isFresh) {
					title = PreferencesFragment.this.getString(R.string.pref_version_check_fresh_title);
					content = PreferencesFragment.this.getString(R.string.pref_version_check_fresh_content);
				} else {
					final String rawChangelog = latest.optString("changelog");
					final String changelog = rawChangelog.isEmpty()
							? PreferencesFragment.this.getString(R.string.pref_version_check_changelog_unspecified)
							: rawChangelog;
					title = PreferencesFragment.this.getString(R.string.pref_version_check_need_update_title);
					content = PreferencesFragment.this.getString(
							R.string.pref_version_check_need_update_content,
							latest.optString("version"),
							latest.optInt("build"),
							BuildConfig.VERSION_NAME,
							BuildConfig.VERSION_CODE,
							changelog
					);
				}

				final MaterialAlertDialogBuilder ab = new MaterialAlertDialogBuilder(ctx);
				ab.setTitle(title).setMessage(content);

				if (!isFresh) {
					ab.setPositiveButton(R.string.pref_version_check_need_update_ok, (dialog, which) ->
							Utils.browseUrl(ctx, latest.optString("url")));
				}

				ab.setNegativeButton(android.R.string.cancel, (dialog, which) -> dialog.cancel());

				ab.create().show();
			}

			@Override
			public void onError(final Throwable exception) {
				if (!isAdded() || mProgress != progress) {
					return;
				}

				progress.hide();
				final String reason = exception instanceof UnknownHostException
						? getString(R.string.pref_version_check_no_internet)
						: exception.getMessage();
				Toast.makeText(ctx, getString(R.string.pref_version_check_error, reason), Toast.LENGTH_LONG).show();
			}
		});
	}
}
