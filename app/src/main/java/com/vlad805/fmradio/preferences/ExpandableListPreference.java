package com.vlad805.fmradio.preferences;

import android.content.Context;
import android.graphics.Typeface;
import android.util.AttributeSet;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.preference.ListPreference;
import androidx.preference.Preference;
import androidx.preference.PreferenceGroup;
import androidx.preference.PreferenceManager;
import androidx.preference.PreferenceViewHolder;

import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;

import java.util.Objects;

/**
 * ListPreference that expands inline inside its card instead of opening a modal dialog.
 */
public class ExpandableListPreference extends ListPreference {
	private static final long CHEVRON_ANIMATION_MS = 180L;

	private boolean mExpanded = false;
	private boolean mAnimateChevron = false;

	public ExpandableListPreference(@NonNull final Context context) {
		super(context);
		init();
	}

	public ExpandableListPreference(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		init();
	}

	public ExpandableListPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr
	) {
		super(context, attrs, defStyleAttr);
		init();
	}

	public ExpandableListPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr,
			final int defStyleRes
	) {
		super(context, attrs, defStyleAttr, defStyleRes);
		init();
	}

	private void init() {
		setLayoutResource(R.layout.pref_row_expandable);
	}

	public void collapse() {
		if (!mExpanded) {
			return;
		}
		mExpanded = false;
		mAnimateChevron = true;
		notifyChanged();
	}

	@Override
	protected void onClick() {
		if (!isEnabled()) {
			return;
		}
		final boolean willExpand = !mExpanded;
		if (willExpand) {
			collapseSiblings();
		}
		mExpanded = willExpand;
		mAnimateChevron = true;
		notifyChanged();
	}

	private void collapseSiblings() {
		final PreferenceManager manager = getPreferenceManager();
		if (manager == null || manager.getPreferenceScreen() == null) {
			return;
		}
		collapseOtherExpandables(manager.getPreferenceScreen(), this);
	}

	private static void collapseOtherExpandables(
			@NonNull final PreferenceGroup group,
			@NonNull final ExpandableListPreference except
	) {
		for (int i = 0; i < group.getPreferenceCount(); i++) {
			final Preference child = group.getPreference(i);
			if (child == except) {
				continue;
			}
			if (child instanceof ExpandableListPreference) {
				((ExpandableListPreference) child).collapse();
			} else if (child instanceof PreferenceGroup) {
				collapseOtherExpandables((PreferenceGroup) child, except);
			}
		}
	}

	@Override
	public void setEnabled(final boolean enabled) {
		if (!enabled && mExpanded) {
			mExpanded = false;
			mAnimateChevron = false;
		}
		super.setEnabled(enabled);
	}

	@Override
	public void onBindViewHolder(@NonNull final PreferenceViewHolder holder) {
		super.onBindViewHolder(holder);

		final View chevron = holder.findViewById(R.id.pref_expand_chevron);
		if (chevron != null) {
			chevron.setVisibility(isEnabled() ? View.VISIBLE : View.GONE);
			chevron.animate().cancel();
			final float targetRotation = mExpanded ? 180f : 0f;
			if (mAnimateChevron) {
				mAnimateChevron = false;
				chevron.setRotation(mExpanded ? 0f : 180f);
				chevron.animate()
						.rotation(targetRotation)
						.setDuration(CHEVRON_ANIMATION_MS)
						.start();
			} else {
				chevron.setRotation(targetRotation);
			}
		}

		final LinearLayout container = (LinearLayout) holder.findViewById(R.id.pref_expand_options);
		if (container == null) {
			return;
		}

		if (!mExpanded || !isEnabled()) {
			container.setVisibility(View.GONE);
			container.removeAllViews();
			return;
		}

		final CharSequence[] entries = getEntries();
		final CharSequence[] values = getEntryValues();
		if (entries == null || values == null || entries.length == 0) {
			container.setVisibility(View.GONE);
			container.removeAllViews();
			return;
		}

		container.setVisibility(View.VISIBLE);
		container.removeAllViews();

		final LayoutInflater inflater = LayoutInflater.from(getContext());
		final String currentValue = getValue();
		final int primaryColor = MaterialColors.getColor(
				holder.itemView,
				androidx.appcompat.R.attr.colorPrimary
		);
		final int defaultTextColor = MaterialColors.getColor(
				holder.itemView,
				com.google.android.material.R.attr.colorOnSurface
		);

		final int count = Math.min(entries.length, values.length);
		for (int i = 0; i < count; i++) {
			final CharSequence entryLabel = entries[i];
			final String entryValue = values[i].toString();
			final boolean selected = Objects.equals(currentValue, entryValue);

			final View optionView = inflater.inflate(R.layout.pref_expandable_option, container, false);
			final ImageView check = optionView.findViewById(R.id.option_check);
			final TextView label = optionView.findViewById(R.id.option_label);

			check.setVisibility(selected ? View.VISIBLE : View.INVISIBLE);
			label.setText(entryLabel);
			label.setTextColor(selected ? primaryColor : defaultTextColor);
			label.setTypeface(null, selected ? Typeface.BOLD : Typeface.NORMAL);

			optionView.setOnClickListener(v -> {
				if (!Objects.equals(getValue(), entryValue)) {
					if (callChangeListener(entryValue)) {
						setValue(entryValue);
					}
				}
				mExpanded = false;
				mAnimateChevron = true;
				notifyChanged();
			});

			container.addView(optionView);
		}
	}
}
