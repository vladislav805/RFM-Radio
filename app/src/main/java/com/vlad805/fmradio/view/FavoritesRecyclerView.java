package com.vlad805.fmradio.view;

import android.content.Context;
import android.util.AttributeSet;
import android.view.Menu;
import android.view.View;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.widget.PopupMenu;
import androidx.recyclerview.widget.GridLayoutManager;
import androidx.recyclerview.widget.ItemTouchHelper;
import androidx.recyclerview.widget.RecyclerView;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.controller.FavoriteController;
import com.vlad805.fmradio.helper.EditTextDialog;
import com.vlad805.fmradio.helper.RecyclerItemClickListener;
import com.vlad805.fmradio.helper.Toast;
import com.vlad805.fmradio.models.FavoriteStation;
import com.vlad805.fmradio.view.adapter.FavoritePanelAdapter;

import java.util.List;

public class FavoritesRecyclerView extends RecyclerView implements RecyclerItemClickListener.OnItemClickListener {
	public static final int MENU_REMOVE = 100;
	public static final int MENU_RENAME = 101;

	protected List<FavoriteStation> mStations;
	private GridLayoutManager mLayoutManager;
	private FavoritePanelAdapter mAdapter;
	private FavoriteController mController;
	private final Toast mToast;
	private OnFavoritesChangedListener mOnFavoritesChangedListener;
	private OnStationActionListener mOnStationActionListener;
	private SimpleItemTouchHelperCallback mTouchHelperCallback;
	private boolean mEditMode;

	public interface OnFavoritesChangedListener {
		void onFavoritesChanged();
	}

	public interface OnStationActionListener {
		void onStationSelected(@NonNull FavoriteStation station);
		void onAddCurrentStationRequested();
	}

	public FavoritesRecyclerView(final Context context) {
		this(context, null);
	}

	public FavoritesRecyclerView(final Context context, final AttributeSet attrs) {
		super(context, attrs);

		mToast = Toast.create(context);

		init(context);
	}

	public void setFavoriteController(final FavoriteController controller) {
		mController = controller;
		reload(false);
	}

	public void load() {
		reload(false);
	}

	public void reload(final boolean force) {
		if (mController == null) {
			return;
		}

		if (force) {
			mController.reload();
		}

		syncFromController();
		notifyFavoritesChanged();
	}

	public void syncFromController() {
		if (mController == null) {
			return;
		}
		mStations = mController.getStationsInCurrentList();
		mAdapter.setList(mStations);
	}

	public void setActiveFrequency(final int frequency) {
		mAdapter.setActiveFrequency(frequency);
	}

	public void setOnFavoritesChangedListener(final OnFavoritesChangedListener listener) {
		mOnFavoritesChangedListener = listener;
	}

	public void setOnStationActionListener(@Nullable final OnStationActionListener listener) {
		mOnStationActionListener = listener;
	}

	public int getStationsCount() {
		return mStations == null ? 0 : mStations.size();
	}

	public void setColumnCount(final int columns) {
		final int clamped = columns == 2 ? 2 : 3;
		if (mLayoutManager != null && mLayoutManager.getSpanCount() != clamped) {
			mLayoutManager.setSpanCount(clamped);
		}
	}

	private void init(final Context context) {
		// View.isInEditMode() is for Android Studio Layout Preview, where SharedPreferences are unavailable.
		final int columns = isInEditMode() ? 3 : Storage.get(context).getFavoritesColumns();
		mLayoutManager = new GridLayoutManager(getContext(), columns);
		setLayoutManager(mLayoutManager);

		mAdapter = new FavoritePanelAdapter(context);
		setAdapter(mAdapter);

		mTouchHelperCallback = new SimpleItemTouchHelperCallback(mAdapter, false);
		new ItemTouchHelper(mTouchHelperCallback).attachToRecyclerView(this);

		addOnItemTouchListener(new RecyclerItemClickListener(context, this, this));
	}

	@Override
	public void onItemClick(final View view, final int position) {
		if (mEditMode || mStations == null) {
			return;
		}

		if (!isEnabled()) {
			return;
		}

		if (position < mStations.size()) {
			final FavoriteStation station = mStations.get(position);
			if (mOnStationActionListener != null) {
				mOnStationActionListener.onStationSelected(station);
			}
		}
	}

	public void promptAddStation(final int frequencyKhz, @Nullable final String suggestedTitle) {
		if (mEditMode || mStations == null || !isEnabled()) {
			return;
		}

		setActiveFrequency(frequencyKhz);
		final int existingIndex = findStationIndex(frequencyKhz);

		if (existingIndex >= 0) {
			final FavoriteStation station = mStations.get(existingIndex);
			final String initialTitle = !normalizeStationTitle(station.getTitle()).isEmpty()
					? station.getTitle()
					: normalizeStationTitle(suggestedTitle);
			new EditTextDialog(getContext(), initialTitle, title -> {
				station.setTitle(title);
				mAdapter.notifyItemChanged(existingIndex);
				onFavoriteListUpdated();
			}).setTitle(R.string.popup_station_rename).open();
			return;
		}

		new EditTextDialog(getContext(), normalizeStationTitle(suggestedTitle), title -> {
			final int insertPos = mStations.size();
			final FavoriteStation station = new FavoriteStation(frequencyKhz, title);
			mStations.add(station);
			mAdapter.notifyItemInserted(insertPos);
			onFavoriteListUpdated();
		}).setTitle(R.string.popup_station_create).setHint(R.string.popup_station_create_hint).open();
	}

	@Override
	public void onLongItemClick(final View view, final int position) {
		if (mEditMode || mStations == null) {
			return;
		}

		if (!isEnabled() || position >= mStations.size()) {
			return;
		}

		final FavoriteStation station = mStations.get(position);

		final PopupMenu popupMenu = new PopupMenu(getContext(), view);
		final Menu menu = popupMenu.getMenu();
		menu.add(1, MENU_RENAME, 1, R.string.popup_station_rename);
		menu.add(1, MENU_REMOVE, 2, R.string.popup_station_remove);

		popupMenu.setOnMenuItemClickListener(item -> {
			switch (item.getItemId()) {
				case MENU_REMOVE: {
					mStations.remove(station);
					mAdapter.notifyItemRemoved(position);
					onFavoriteListUpdated();
					break;
				}

				case MENU_RENAME: {
					new EditTextDialog(getContext(), station.getTitle(), title -> {
						station.setTitle(title);
						mAdapter.notifyItemChanged(position);
						onFavoriteListUpdated();
					}).setTitle(R.string.popup_station_rename).open();
					break;
				}
			}
			return true;
		});

		popupMenu.show();
	}

	public void onFavoriteListUpdated() {
		if (mController != null) {
			mController.save();
		}
		notifyFavoritesChanged();
	}

	public void setEditMode(final boolean editMode) {
		if (mEditMode == editMode) {
			return;
		}

		final boolean wasEditMode = mEditMode;
		mEditMode = editMode;
		mAdapter.setEditMode(editMode);
		if (mTouchHelperCallback != null) {
			mTouchHelperCallback.setLongPressDragEnabled(editMode);
		}

		if (wasEditMode && !editMode) {
			onFavoriteListUpdated();
		}
	}

	public boolean hasFrequency(final int frequency) {
		return findStationIndex(frequency) >= 0;
	}

	private int findStationIndex(final int frequency) {
		if (frequency <= 0 || mStations == null) {
			return -1;
		}

		for (int i = 0; i < mStations.size(); i++) {
			if (mStations.get(i).getFrequency() == frequency) {
				return i;
			}
		}

		return -1;
	}

	private String normalizeStationTitle(final String title) {
		return title == null ? "" : title.trim();
	}

	private void notifyFavoritesChanged() {
		if (mOnFavoritesChangedListener != null) {
			mOnFavoritesChangedListener.onFavoritesChanged();
		}
	}
}
