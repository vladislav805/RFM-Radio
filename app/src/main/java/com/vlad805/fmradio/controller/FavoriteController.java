package com.vlad805.fmradio.controller;

import android.content.Context;
import android.util.Log;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.models.FavoriteStation;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CopyOnWriteArraySet;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/**
 * In-process singleton managing favorite station lists backed by SQLite ({@link FavoritesStore}).
 */
public class FavoriteController {
	public interface OnFavoritesChangeListener {
		void onFavoritesChanged(@NonNull String currentListName, @NonNull List<FavoriteStation> stations);
	}

	public static final class FavoriteListError extends Error {
		public enum Reason {
			INVALID_NAME,
			ALREADY_EXISTS,
			NOT_FOUND,
			RENAME_FAILED
		}

		private final Reason mReason;

		public FavoriteListError(@NonNull final Reason reason, @NonNull final String message) {
			super(message);
			mReason = reason;
		}

		@NonNull
		public Reason getReason() {
			return mReason;
		}
	}

	private static final String TAG = "FavoriteController";
	private static final String KEY_JSON_ITEMS = "items";
	private static final String KEY_JSON_FREQUENCY = "frequency";
	private static final String KEY_JSON_TITLE = "title";
	private static final String JSON_EXT = ".json";
	private static final int MAX_LIST_NAME_LENGTH = 64;
	private static final Pattern INVALID_NAME_CHARS = Pattern.compile("[\\x00-\\x1F\\x7F]");
	private static final Pattern EXPORT_FILENAME_UNSAFE = Pattern.compile("[\\x00-\\x1F/\\\\:*?\"<>|]+");

	public static final String DEFAULT_NAME = Storage.DEFAULT_FAVORITES_LIST;
	public static final int MAX_IMPORT_BYTES = 1024 * 1024;

	private static volatile FavoriteController sInstance;

	private final FavoritesStore mStore;
	private final Storage mStorage;
	private final Set<OnFavoritesChangeListener> mListeners = new CopyOnWriteArraySet<>();

	private List<FavoriteStation> mList;
	private Map<Integer, String> mTitleByFrequency = Collections.emptyMap();

	@NonNull
	public static FavoriteController get(@NonNull final Context context) {
		FavoriteController instance = sInstance;
		if (instance == null) {
			synchronized (FavoriteController.class) {
				instance = sInstance;
				if (instance == null) {
					final Context appContext = context.getApplicationContext();
					instance = new FavoriteController(appContext, Storage.get(appContext));
					sInstance = instance;
				}
			}
		}
		return instance;
	}

	FavoriteController(@NonNull final Context context, @NonNull final Storage storage) {
		mStore = new FavoritesDatabase(context);
		mStorage = storage;
		migrateJsonFilesIfNeeded(context);
	}

	FavoriteController(@NonNull final FavoritesStore store, @NonNull final Storage storage) {
		mStore = store;
		mStorage = storage;
		mStore.createList(DEFAULT_NAME);
	}

	public void addOnChangeListener(@NonNull final OnFavoritesChangeListener listener) {
		mListeners.add(listener);
	}

	public void removeOnChangeListener(@NonNull final OnFavoritesChangeListener listener) {
		mListeners.remove(listener);
	}

	private void notifyListeners() {
		final String currentList = getCurrentFavoriteList();
		final List<FavoriteStation> snapshot = Collections.unmodifiableList(
				new ArrayList<>(getStationsInCurrentList())
		);
		for (final OnFavoritesChangeListener listener : mListeners) {
			listener.onFavoritesChanged(currentList, snapshot);
		}
	}

	private void rebuildTitleCache() {
		final Map<Integer, String> cache = new HashMap<>();
		if (mList != null) {
			for (final FavoriteStation station : mList) {
				cache.put(station.getFrequency(), station.getTitle());
			}
		}
		mTitleByFrequency = cache;
	}

	@Nullable
	public String getFavoriteTitle(final int frequencyKhz) {
		if (mList == null) {
			reload();
		}
		return mTitleByFrequency.get(frequencyKhz);
	}

	public void replaceCurrentListStations(@NonNull final List<FavoriteStation> stations) {
		mList = new ArrayList<>(stations);
		save();
	}

	/**
	 * Returns all favorite list names sorted alphabetically.
	 */
	@NonNull
	public List<String> getFavoriteLists() {
		return mStore.getListNames();
	}

	public int getStationsCountInList(@NonNull final String name) {
		return mStore.getStationsCount(name);
	}

	/**
	 * Returns the name of the active favorite list.
	 */
	@NonNull
	public String getCurrentFavoriteList() {
		return mStorage.getCurrentFavoriteList();
	}

	/**
	 * Switches the active favorite list by name.
	 */
	public void setCurrentFavoriteList(@NonNull final String name) throws FileNotFoundException {
		if (!mStore.listExists(name)) {
			throw new FileNotFoundException("Favorite list not found: '" + name + "'");
		}

		mStorage.setCurrentFavoriteList(name);
		reload();
		notifyListeners();
	}

	/**
	 * Returns stations in the active favorite list.
	 */
	@NonNull
	public List<FavoriteStation> getStationsInCurrentList() {
		if (mList == null) {
			reload();
		}

		return mList;
	}

	/**
	 * Validates a favorite list name.
	 * @return true if the name is invalid.
	 */
	public boolean isInvalidName(@Nullable final String name) {
		if (name == null) {
			return true;
		}

		final String trimmed = name.trim();
		if (trimmed.isEmpty() || trimmed.length() > MAX_LIST_NAME_LENGTH) {
			return true;
		}

		return INVALID_NAME_CHARS.matcher(trimmed).find();
	}

	/**
	 * Checks whether a list with the given name already exists.
	 */
	public boolean isAlreadyExists(@Nullable final String name) {
		if (name == null || name.trim().isEmpty()) {
			return false;
		}

		return mStore.listExists(name.trim());
	}

	/**
	 * Creates a new empty favorite list.
	 */
	public boolean addList(@NonNull final String rawName) {
		final String name = rawName.trim();

		if (isInvalidName(name)) {
			throw new FavoriteListError(FavoriteListError.Reason.INVALID_NAME, "Invalid name");
		}

		if (isAlreadyExists(name)) {
			throw new FavoriteListError(FavoriteListError.Reason.ALREADY_EXISTS, "List with this name already exists");
		}

		mStore.createList(name);
		notifyListeners();
		return true;
	}

	public boolean renameList(@NonNull final String oldName, @NonNull final String rawNewName) {
		if (DEFAULT_NAME.equals(oldName)) {
			return false;
		}

		final String newName = rawNewName.trim();

		if (isInvalidName(newName)) {
			throw new FavoriteListError(FavoriteListError.Reason.INVALID_NAME, "Invalid name");
		}

		if (oldName.equals(newName)) {
			return true;
		}

		if (!mStore.listExists(oldName)) {
			throw new FavoriteListError(FavoriteListError.Reason.NOT_FOUND, "List not found");
		}

		if (!oldName.equalsIgnoreCase(newName) && isAlreadyExists(newName)) {
			throw new FavoriteListError(FavoriteListError.Reason.ALREADY_EXISTS, "List with this name already exists");
		}

		if (!mStore.renameList(oldName, newName)) {
			throw new FavoriteListError(FavoriteListError.Reason.RENAME_FAILED, "Cannot rename list");
		}

		if (oldName.equals(getCurrentFavoriteList())) {
			mStorage.setCurrentFavoriteList(newName);
			reload();
		}

		notifyListeners();
		return true;
	}

	@NonNull
	public String importList(@NonNull final String suggestedName, @NonNull final InputStream inputStream) throws IOException {
		final String importedJson = readInputStream(inputStream);
		final List<FavoriteStation> stations = parseStationsJson(importedJson);

		final String baseName = sanitizeImportedName(suggestedName);
		final String finalName = makeUniqueListName(baseName);

		mStore.saveStations(finalName, stations);
		notifyListeners();
		return finalName;
	}

	public void exportCurrentList(@NonNull final OutputStream outputStream) throws IOException {
		exportList(getCurrentFavoriteList(), outputStream);
	}

	public void exportList(@NonNull final String listName, @NonNull final OutputStream outputStream) throws IOException {
		if (!mStore.listExists(listName)) {
			throw new FileNotFoundException("List not found: " + listName);
		}

		final String json = serializeStationsToJson(mStore.getStations(listName));
		try (OutputStream output = outputStream) {
			output.write(json.getBytes(StandardCharsets.UTF_8));
		}
	}

	public void exportAllLists(@NonNull final OutputStream outputStream) throws IOException {
		exportLists(outputStream, getFavoriteLists());
	}

	public void exportLists(
			@NonNull final OutputStream outputStream,
			@NonNull final List<String> listNames
	) throws IOException {
		final Set<String> usedEntries = new HashSet<>();

		try (ZipOutputStream zipOutputStream = new ZipOutputStream(outputStream)) {
			for (final String listName : listNames) {
				if (!mStore.listExists(listName)) {
					continue;
				}

				final String baseEntryName = sanitizeExportFilename(listName);
				String entryName = baseEntryName + JSON_EXT;
				int suffix = 1;
				while (!usedEntries.add(entryName.toLowerCase(Locale.US))) {
					entryName = baseEntryName + "_" + suffix + JSON_EXT;
					suffix++;
				}

				final byte[] jsonBytes = serializeStationsToJson(mStore.getStations(listName))
						.getBytes(StandardCharsets.UTF_8);

				zipOutputStream.putNextEntry(new ZipEntry(entryName));
				zipOutputStream.write(jsonBytes);
				zipOutputStream.closeEntry();
			}
			zipOutputStream.finish();
		}
	}

	/**
	 * Removes a favorite list. The default list cannot be removed.
	 */
	public boolean removeList(@NonNull final String name) {
		if (DEFAULT_NAME.equals(name)) {
			return false;
		}

		final boolean wasCurrent = getCurrentFavoriteList().equals(name);
		if (wasCurrent) {
			mStorage.setCurrentFavoriteList(DEFAULT_NAME);
			mStore.createList(DEFAULT_NAME);
		}

		final boolean deleted = mStore.deleteList(name);

		if (wasCurrent) {
			reload();
			notifyListeners();
		} else if (deleted) {
			notifyListeners();
		}

		return deleted;
	}

	/**
	 * Reloads the active list from persistent storage.
	 */
	public void reload() {
		final String current = getCurrentFavoriteList();
		if (!mStore.listExists(current)) {
			mStore.createList(current);
		}
		mList = new ArrayList<>(mStore.getStations(current));
		rebuildTitleCache();
	}

	/**
	 * Persists the in-memory active list to storage and notifies listeners.
	 */
	public void save() {
		if (mList == null) {
			mList = new ArrayList<>();
		}
		mStore.saveStations(getCurrentFavoriteList(), mList);
		rebuildTitleCache();
		notifyListeners();
	}

	@NonNull
	public static String sanitizeExportFilename(@NonNull final String listName) {
		String safe = EXPORT_FILENAME_UNSAFE.matcher(listName.trim()).replaceAll("_");
		safe = safe.replaceAll("^\\.+|\\.+$", "").trim();

		if (safe.isEmpty()) {
			return "favorites";
		}

		return safe;
	}

	private void migrateJsonFilesIfNeeded(@NonNull final Context context) {
		mStore.createList(DEFAULT_NAME);

		final File externalFilesDir = context.getExternalFilesDir(null);
		if (externalFilesDir != null) {
			final File appFavoritesDir = new File(externalFilesDir, "favorites");
			importJsonDirectory(appFavoritesDir);
		}

		ensureCurrentListExists();
	}

	private void importJsonDirectory(@NonNull final File dir) {
		if (!dir.isDirectory()) {
			return;
		}

		final File[] files = dir.listFiles((d, name) -> name.toLowerCase(Locale.US).endsWith(JSON_EXT));
		if (files == null || files.length == 0) {
			return;
		}

		for (final File file : files) {
			final String fileName = file.getName();
			final String listName = fileName.substring(0, fileName.length() - JSON_EXT.length()).trim();
			if (isInvalidName(listName)) {
				continue;
			}

			try (FileInputStream input = new FileInputStream(file)) {
				final String json = readInputStream(input);
				final List<FavoriteStation> stations = parseStationsJson(json);

				if (
						!mStore.listExists(listName) ||
						(DEFAULT_NAME.equals(listName) && mStore.getStationsCount(listName) == 0)
				) {
					mStore.saveStations(listName, stations);
				}

				if (!file.delete()) {
					Log.w(TAG, "Could not delete migrated favorites file: " + file.getAbsolutePath());
				}
			} catch (final IOException e) {
				Log.w(TAG, "Skipping unreadable legacy favorites file: " + file.getName(), e);
			}
		}

		final String[] remaining = dir.list();
		if (remaining != null && remaining.length == 0) {
			//noinspection ResultOfMethodCallIgnored
			dir.delete();
		}
	}

	private void ensureCurrentListExists() {
		final String current = getCurrentFavoriteList();

		if (!mStore.listExists(current)) {
			mStorage.setCurrentFavoriteList(DEFAULT_NAME);
		}
	}

	@NonNull
	private static String readInputStream(@NonNull final InputStream inputStream) throws IOException {
		try (InputStream input = inputStream; ByteArrayOutputStream output = new ByteArrayOutputStream()) {
			final byte[] buffer = new byte[8192];
			int read;
			while ((read = input.read(buffer)) != -1) {
				if (output.size() + read > MAX_IMPORT_BYTES) {
					throw new IOException("Favorites import file is too large");
				}
				output.write(buffer, 0, read);
			}
			return new String(output.toByteArray(), StandardCharsets.UTF_8);
		}
	}

	@NonNull
	static List<FavoriteStation> parseStationsJson(@NonNull final String json) throws IOException {
		try {
			final JSONObject object = new JSONObject(json);
			final JSONArray items = object.getJSONArray(KEY_JSON_ITEMS);
			final List<FavoriteStation> stations = new ArrayList<>(items.length());

			for (int i = 0; i < items.length(); i++) {
				final JSONObject entry = items.getJSONObject(i);
				final int frequency = entry.getInt(KEY_JSON_FREQUENCY);
				final String title = entry.optString(KEY_JSON_TITLE, "");

				stations.add(new FavoriteStation(frequency, title));
			}

			return stations;
		} catch (final JSONException e) {
			throw new IOException("Invalid favorites JSON", e);
		}
	}

	@NonNull
	static String serializeStationsToJson(@NonNull final List<FavoriteStation> stations) throws IOException {
		try {
			final JSONArray items = new JSONArray();

			for (final FavoriteStation station : stations) {
				final JSONObject entry = new JSONObject();
				entry.put(KEY_JSON_FREQUENCY, station.getFrequency());
				entry.put(KEY_JSON_TITLE, station.getTitle());
				items.put(entry);
			}

			return new JSONObject().put(KEY_JSON_ITEMS, items).toString();
		} catch (final JSONException e) {
			throw new IOException("Failed to serialize favorites JSON", e);
		}
	}

	@NonNull
	private String sanitizeImportedName(@NonNull final String suggestedName) {
		String baseName = suggestedName;
		final int slashIndex = baseName.lastIndexOf('/');
		if (slashIndex >= 0 && slashIndex + 1 < baseName.length()) {
			baseName = baseName.substring(slashIndex + 1);
		}

		final int dotIndex = baseName.lastIndexOf('.');
		if (dotIndex > 0) {
			baseName = baseName.substring(0, dotIndex);
		}

		baseName = INVALID_NAME_CHARS.matcher(baseName).replaceAll(" ").trim();
		if (baseName.length() > MAX_LIST_NAME_LENGTH) {
			baseName = baseName.substring(0, MAX_LIST_NAME_LENGTH).trim();
		}

		if (baseName.isEmpty() || isInvalidName(baseName)) {
			return "imported";
		}

		return baseName;
	}

	@NonNull
	private String makeUniqueListName(@NonNull final String baseName) {
		if (!isAlreadyExists(baseName)) {
			return baseName;
		}

		int suffix = 1;
		while (isAlreadyExists(baseName + "_" + suffix)) {
			suffix++;
		}

		return baseName + "_" + suffix;
	}
}
