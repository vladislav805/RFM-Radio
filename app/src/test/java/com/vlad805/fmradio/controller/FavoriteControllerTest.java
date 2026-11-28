package com.vlad805.fmradio.controller;

import android.content.SharedPreferences;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.models.FavoriteStation;

import org.junit.Before;
import org.junit.Test;

import java.io.FileNotFoundException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

public class FavoriteControllerTest {
    private Storage storage;
    private InMemoryFavoritesStore store;
    private FavoriteController controller;

    @Before
    public void setUp() {
        storage = new Storage(new InMemorySharedPreferences());
        store = new InMemoryFavoritesStore();
        controller = new FavoriteController(store, storage);
    }

    @Test
    public void notifiesListenerAndUpdatesTitleCacheOnSaveAndRenameAndRemove() {
        final List<ChangeEvent> events = new ArrayList<>();
        final FavoriteController.OnFavoritesChangeListener listener =
                (listName, stations) -> events.add(new ChangeEvent(listName, stations));
        controller.addOnChangeListener(listener);

        final List<FavoriteStation> stations = controller.getStationsInCurrentList();
        stations.add(new FavoriteStation(101700, "Radio Rock"));
        stations.add(new FavoriteStation(98500, "Jazz FM"));
        controller.save();

        assertEquals(1, events.size());
        assertEquals(FavoriteController.DEFAULT_NAME, events.get(0).listName);
        assertEquals(2, events.get(0).stations.size());
        assertEquals("Radio Rock", controller.getFavoriteTitle(101700));
        assertEquals("Jazz FM", controller.getFavoriteTitle(98500));
        assertNull(controller.getFavoriteTitle(88000));

        // Rename a station
        stations.get(0).setTitle("Classic Rock");
        controller.save();
        assertEquals(2, events.size());
        assertEquals("Classic Rock", controller.getFavoriteTitle(101700));

        // Remove a station
        stations.remove(1);
        controller.save();
        assertEquals(3, events.size());
        assertNull(controller.getFavoriteTitle(98500));

        // Removing listener stops notifications
        controller.removeOnChangeListener(listener);
        stations.add(new FavoriteStation(104200, "Pop"));
        controller.save();
        assertEquals(3, events.size());
        assertEquals("Pop", controller.getFavoriteTitle(104200));
    }

    @Test
    public void replaceCurrentListStationsReplacesContentRebuildsCacheAndNotifies() {
        final List<ChangeEvent> events = new ArrayList<>();
        controller.addOnChangeListener((listName, stations) -> events.add(new ChangeEvent(listName, stations)));

        controller.getStationsInCurrentList().add(new FavoriteStation(87500, "Old Station"));
        controller.save();
        events.clear();

        controller.replaceCurrentListStations(Arrays.asList(
                new FavoriteStation(90100, "First"),
                new FavoriteStation(107900, "")
        ));

        assertEquals(1, events.size());
        assertEquals(2, events.get(0).stations.size());
        assertNull(controller.getFavoriteTitle(87500));
        assertEquals("First", controller.getFavoriteTitle(90100));
        assertEquals("", controller.getFavoriteTitle(107900));

        // Verify persistence across reload
        controller.reload();
        assertEquals(2, controller.getStationsInCurrentList().size());
        assertEquals("First", controller.getFavoriteTitle(90100));
    }

    @Test
    public void switchingRenamingAndRemovingListsUpdatesCacheAndNotifiesListeners() throws FileNotFoundException {
        final List<ChangeEvent> events = new ArrayList<>();
        controller.addOnChangeListener((listName, stations) -> events.add(new ChangeEvent(listName, stations)));

        // Populate default list
        controller.replaceCurrentListStations(Collections.singletonList(new FavoriteStation(100000, "DefaultOne")));
        assertEquals("DefaultOne", controller.getFavoriteTitle(100000));

        // Create and switch to second list (supports spaces & non-ASCII names)
        controller.addList("Москва FM");
        events.clear();

        controller.setCurrentFavoriteList("Москва FM");
        assertEquals(1, events.size());
        assertEquals("Москва FM", events.get(0).listName);
        assertTrue(events.get(0).stations.isEmpty());
        assertNull(controller.getFavoriteTitle(100000));

        controller.replaceCurrentListStations(Collections.singletonList(new FavoriteStation(102500, "CityFM")));
        assertEquals("CityFM", controller.getFavoriteTitle(102500));
        assertEquals(1, controller.getStationsCountInList("Москва FM"));

        // Rename active list
        events.clear();
        assertTrue(controller.renameList("Москва FM", "Metro Stations"));
        assertEquals("Metro Stations", controller.getCurrentFavoriteList());
        assertEquals("CityFM", controller.getFavoriteTitle(102500));
        assertEquals(1, events.size());
        assertEquals("Metro Stations", events.get(0).listName);

        // Remove active list -> falls back to default
        events.clear();
        assertTrue(controller.removeList("Metro Stations"));
        assertEquals(FavoriteController.DEFAULT_NAME, controller.getCurrentFavoriteList());
        assertEquals("DefaultOne", controller.getFavoriteTitle(100000));
        assertNull(controller.getFavoriteTitle(102500));
        assertEquals(1, events.size());
        assertEquals(FavoriteController.DEFAULT_NAME, events.get(0).listName);
    }

    @Test
    public void listNameValidationAndExportSanitization() {
        assertFalse(controller.isInvalidName("My Stations"));
        assertFalse(controller.isInvalidName("Дорога 2026"));
        assertFalse(controller.isInvalidName("Rock / Pop"));
        assertTrue(controller.isInvalidName(""));
        assertTrue(controller.isInvalidName("   "));
        assertTrue(controller.isInvalidName("line\nbreak"));
        assertTrue(controller.isInvalidName("null\0byte"));

        assertEquals("My_Stations", FavoriteController.sanitizeExportFilename("My:Stations"));
        assertEquals("Rock _ Pop", FavoriteController.sanitizeExportFilename("Rock / Pop"));
        assertEquals("Дорога 2026", FavoriteController.sanitizeExportFilename("Дорога 2026"));
        assertEquals("favorites", FavoriteController.sanitizeExportFilename("..."));
    }

    private static final class ChangeEvent {
        final String listName;
        final List<FavoriteStation> stations;

        ChangeEvent(final String listName, final List<FavoriteStation> stations) {
            this.listName = listName;
            this.stations = stations;
        }
    }

    private static final class InMemoryFavoritesStore implements FavoritesStore {
        private final Map<String, List<FavoriteStation>> lists = new LinkedHashMap<>();

        @Nullable
        private String findKey(@NonNull final String name) {
            for (final String key : lists.keySet()) {
                if (key.equalsIgnoreCase(name)) {
                    return key;
                }
            }
            return null;
        }

        @NonNull
        @Override
        public List<String> getListNames() {
            final List<String> names = new ArrayList<>(lists.keySet());
            names.sort((a, b) -> a.toLowerCase(Locale.US).compareTo(b.toLowerCase(Locale.US)));
            return names;
        }

        @Override
        public boolean listExists(@NonNull final String name) {
            return findKey(name) != null;
        }

        @Override
        public int getStationsCount(@NonNull final String listName) {
            final String key = findKey(listName);
            return key != null ? lists.get(key).size() : 0;
        }

        @NonNull
        @Override
        public List<FavoriteStation> getStations(@NonNull final String listName) {
            final String key = findKey(listName);
            if (key == null) {
                return new ArrayList<>();
            }
            final List<FavoriteStation> copy = new ArrayList<>();
            for (final FavoriteStation station : lists.get(key)) {
                copy.add(new FavoriteStation(station.getFrequency(), station.getTitle()));
            }
            return copy;
        }

        @Override
        public void saveStations(@NonNull final String listName, @NonNull final List<FavoriteStation> stations) {
            final String existing = findKey(listName);
            final String key = existing != null ? existing : listName;
            final List<FavoriteStation> copy = new ArrayList<>(stations.size());
            for (final FavoriteStation station : stations) {
                copy.add(new FavoriteStation(station.getFrequency(), station.getTitle()));
            }
            lists.put(key, copy);
        }

        @Override
        public void createList(@NonNull final String name) {
            if (findKey(name) == null) {
                lists.put(name, new ArrayList<>());
            }
        }

        @Override
        public boolean renameList(@NonNull final String oldName, @NonNull final String newName) {
            final String key = findKey(oldName);
            if (key == null) {
                return false;
            }
            final List<FavoriteStation> items = lists.remove(key);
            lists.put(newName, items);
            return true;
        }

        @Override
        public boolean deleteList(@NonNull final String name) {
            final String key = findKey(name);
            if (key == null) {
                return false;
            }
            lists.remove(key);
            return true;
        }
    }

    private static final class InMemorySharedPreferences implements SharedPreferences {
        private final Map<String, Object> values = new HashMap<>();

        @Override
        public Map<String, ?> getAll() {
            return Collections.unmodifiableMap(new HashMap<>(values));
        }

        @Nullable
        @Override
        public String getString(final String key, @Nullable final String defValue) {
            final Object v = values.get(key);
            return v != null ? (String) v : defValue;
        }

        @Nullable
        @Override
        @SuppressWarnings("unchecked")
        public Set<String> getStringSet(final String key, @Nullable final Set<String> defValues) {
            final Object v = values.get(key);
            return v != null ? new HashSet<>((Set<String>) v) : defValues;
        }

        @Override
        public int getInt(final String key, final int defValue) {
            final Object v = values.get(key);
            return v != null ? (Integer) v : defValue;
        }

        @Override
        public long getLong(final String key, final long defValue) {
            final Object v = values.get(key);
            return v != null ? (Long) v : defValue;
        }

        @Override
        public float getFloat(final String key, final float defValue) {
            final Object v = values.get(key);
            return v != null ? (Float) v : defValue;
        }

        @Override
        public boolean getBoolean(final String key, final boolean defValue) {
            final Object v = values.get(key);
            return v != null ? (Boolean) v : defValue;
        }

        @Override
        public boolean contains(final String key) {
            return values.containsKey(key);
        }

        @Override
        public Editor edit() {
            return new Editor() {
                private final Map<String, Object> staged = new HashMap<>();
                private final Set<String> removals = new HashSet<>();
                private boolean clear = false;

                @Override
                public Editor putString(final String key, @Nullable final String value) {
                    staged.put(key, value);
                    return this;
                }

                @Override
                public Editor putStringSet(final String key, @Nullable final Set<String> vals) {
                    staged.put(key, vals != null ? new HashSet<>(vals) : null);
                    return this;
                }

                @Override
                public Editor putInt(final String key, final int value) {
                    staged.put(key, value);
                    return this;
                }

                @Override
                public Editor putLong(final String key, final long value) {
                    staged.put(key, value);
                    return this;
                }

                @Override
                public Editor putFloat(final String key, final float value) {
                    staged.put(key, value);
                    return this;
                }

                @Override
                public Editor putBoolean(final String key, final boolean value) {
                    staged.put(key, value);
                    return this;
                }

                @Override
                public Editor remove(final String key) {
                    removals.add(key);
                    return this;
                }

                @Override
                public Editor clear() {
                    clear = true;
                    return this;
                }

                @Override
                public boolean commit() {
                    apply();
                    return true;
                }

                @Override
                public void apply() {
                    if (clear) {
                        values.clear();
                    }
                    for (final String key : removals) {
                        values.remove(key);
                    }
                    for (final Map.Entry<String, Object> entry : staged.entrySet()) {
                        if (entry.getValue() == null) {
                            values.remove(entry.getKey());
                        } else {
                            values.put(entry.getKey(), entry.getValue());
                        }
                    }
                }
            };
        }

        @Override
        public void registerOnSharedPreferenceChangeListener(final OnSharedPreferenceChangeListener listener) {}

        @Override
        public void unregisterOnSharedPreferenceChangeListener(final OnSharedPreferenceChangeListener listener) {}
    }
}
