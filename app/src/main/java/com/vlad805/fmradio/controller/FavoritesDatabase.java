package com.vlad805.fmradio.controller;

import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.sqlite.SQLiteDatabase;
import android.database.sqlite.SQLiteOpenHelper;

import androidx.annotation.NonNull;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.models.FavoriteStation;

import java.util.ArrayList;
import java.util.List;

/**
 * SQLite-backed storage for favorite station lists and stations.
 */
public final class FavoritesDatabase extends SQLiteOpenHelper implements FavoritesStore {
    private static final String DATABASE_NAME = "favorites.db";
    private static final int DATABASE_VERSION = 1;

    private static final String TABLE_LIST = "favorite_list";
    private static final String COL_LIST_ID = "id";
    private static final String COL_LIST_NAME = "name";

    private static final String TABLE_STATION = "favorite_station";
    private static final String COL_STATION_ID = "id";
    private static final String COL_STATION_LIST_ID = "list_id";
    private static final String COL_STATION_FREQUENCY = "frequency";
    private static final String COL_STATION_TITLE = "title";
    private static final String COL_STATION_POSITION = "position";

    public FavoritesDatabase(@NonNull final Context context) {
        super(context.getApplicationContext(), DATABASE_NAME, null, DATABASE_VERSION);
    }

    @Override
    public void onConfigure(final SQLiteDatabase db) {
        super.onConfigure(db);
        db.setForeignKeyConstraintsEnabled(true);
    }

    @Override
    public void onCreate(final SQLiteDatabase db) {
        db.execSQL(
                "CREATE TABLE " + TABLE_LIST + " (" +
                        COL_LIST_ID + " INTEGER PRIMARY KEY AUTOINCREMENT, " +
                        COL_LIST_NAME + " TEXT NOT NULL UNIQUE COLLATE NOCASE" +
                        ")"
        );

        db.execSQL(
                "CREATE TABLE " + TABLE_STATION + " (" +
                        COL_STATION_ID + " INTEGER PRIMARY KEY AUTOINCREMENT, " +
                        COL_STATION_LIST_ID + " INTEGER NOT NULL, " +
                        COL_STATION_FREQUENCY + " INTEGER NOT NULL, " +
                        COL_STATION_TITLE + " TEXT NOT NULL DEFAULT '', " +
                        COL_STATION_POSITION + " INTEGER NOT NULL, " +
                        "FOREIGN KEY (" + COL_STATION_LIST_ID + ") REFERENCES " +
                        TABLE_LIST + "(" + COL_LIST_ID + ") ON DELETE CASCADE" +
                        ")"
        );

        db.execSQL(
                "CREATE INDEX idx_favorite_station_list_pos ON " + TABLE_STATION +
                        "(" + COL_STATION_LIST_ID + ", " + COL_STATION_POSITION + ")"
        );

        ensureListRow(db, Storage.DEFAULT_FAVORITES_LIST);
    }

    @Override
    public void onUpgrade(final SQLiteDatabase db, final int oldVersion, final int newVersion) {
    }

    @NonNull
    @Override
    public synchronized List<String> getListNames() {
        final SQLiteDatabase db = getReadableDatabase();
        final List<String> names = new ArrayList<>();

        try (Cursor cursor = db.query(
                TABLE_LIST,
                new String[]{ COL_LIST_NAME },
                null,
                null,
                null,
                null,
                COL_LIST_NAME + " COLLATE NOCASE ASC"
        )) {
            while (cursor.moveToNext()) {
                names.add(cursor.getString(0));
            }
        }

        return names;
    }

    @Override
    public synchronized boolean listExists(@NonNull final String name) {
        final SQLiteDatabase db = getReadableDatabase();
        return findListId(db, name) >= 0L;
    }

    @Override
    public synchronized int getStationsCount(@NonNull final String listName) {
        final SQLiteDatabase db = getReadableDatabase();
        final String sql =
                "SELECT COUNT(*) FROM " + TABLE_STATION + " s " +
                        "INNER JOIN " + TABLE_LIST + " l ON s." + COL_STATION_LIST_ID + " = l." + COL_LIST_ID + " " +
                        "WHERE l." + COL_LIST_NAME + " = ?";

        try (Cursor cursor = db.rawQuery(sql, new String[]{ listName })) {
            if (cursor.moveToFirst()) {
                return cursor.getInt(0);
            }
        }

        return 0;
    }

    @NonNull
    @Override
    public synchronized List<FavoriteStation> getStations(@NonNull final String listName) {
        final SQLiteDatabase db = getReadableDatabase();
        final List<FavoriteStation> stations = new ArrayList<>();
        final String sql =
                "SELECT s." + COL_STATION_FREQUENCY + ", s." + COL_STATION_TITLE + " " +
                        "FROM " + TABLE_STATION + " s " +
                        "INNER JOIN " + TABLE_LIST + " l ON s." + COL_STATION_LIST_ID + " = l." + COL_LIST_ID + " " +
                        "WHERE l." + COL_LIST_NAME + " = ? " +
                        "ORDER BY s." + COL_STATION_POSITION + " ASC, s." + COL_STATION_ID + " ASC";

        try (Cursor cursor = db.rawQuery(sql, new String[]{ listName })) {
            while (cursor.moveToNext()) {
                final int frequency = cursor.getInt(0);
                final String title = cursor.getString(1);
                stations.add(new FavoriteStation(frequency, title != null ? title : ""));
            }
        }

        return stations;
    }

    @Override
    public synchronized void saveStations(
            @NonNull final String listName,
            @NonNull final List<FavoriteStation> stations
    ) {
        final SQLiteDatabase db = getWritableDatabase();
        db.beginTransaction();

        try {
            final long listId = ensureListRow(db, listName);
            db.delete(TABLE_STATION, COL_STATION_LIST_ID + " = ?", new String[]{ String.valueOf(listId) });

            final ContentValues values = new ContentValues();

            for (int i = 0; i < stations.size(); i++) {
                final FavoriteStation station = stations.get(i);
                values.clear();
                values.put(COL_STATION_LIST_ID, listId);
                values.put(COL_STATION_FREQUENCY, station.getFrequency());
                values.put(COL_STATION_TITLE, station.getTitle() != null ? station.getTitle() : "");
                values.put(COL_STATION_POSITION, i);
                db.insertOrThrow(TABLE_STATION, null, values);
            }

            db.setTransactionSuccessful();
        } finally {
            db.endTransaction();
        }
    }

    @Override
    public synchronized void createList(@NonNull final String name) {
        final SQLiteDatabase db = getWritableDatabase();
        ensureListRow(db, name);
    }

    @Override
    public synchronized boolean renameList(@NonNull final String oldName, @NonNull final String newName) {
        final SQLiteDatabase db = getWritableDatabase();
        final ContentValues values = new ContentValues();
        values.put(COL_LIST_NAME, newName);

        final int updated = db.update(
                TABLE_LIST,
                values,
                COL_LIST_NAME + " = ?",
                new String[]{ oldName }
        );

        return updated > 0;
    }

    @Override
    public synchronized boolean deleteList(@NonNull final String name) {
        final SQLiteDatabase db = getWritableDatabase();
        final int deleted = db.delete(
                TABLE_LIST,
                COL_LIST_NAME + " = ?",
                new String[]{ name }
        );

        return deleted > 0;
    }

    private long findListId(@NonNull final SQLiteDatabase db, @NonNull final String name) {
        try (Cursor cursor = db.query(
                TABLE_LIST,
                new String[]{ COL_LIST_ID },
                COL_LIST_NAME + " = ?",
                new String[]{ name },
                null,
                null,
                null
        )) {
            if (cursor.moveToFirst()) {
                return cursor.getLong(0);
            }
        }

        return -1L;
    }

    private long ensureListRow(@NonNull final SQLiteDatabase db, @NonNull final String name) {
        final long existing = findListId(db, name);
        if (existing >= 0L) {
            return existing;
        }

        final ContentValues values = new ContentValues();
        values.put(COL_LIST_NAME, name);
        return db.insertOrThrow(TABLE_LIST, null, values);
    }
}
