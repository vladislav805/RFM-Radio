package com.vlad805.fmradio.controller;

import androidx.annotation.NonNull;

import com.vlad805.fmradio.models.FavoriteStation;

import java.util.List;

/**
 * Persistence contract for favorite station lists and their ordered stations.
 */
public interface FavoritesStore {
    @NonNull
    List<String> getListNames();

    boolean listExists(@NonNull String name);

    int getStationsCount(@NonNull String listName);

    @NonNull
    List<FavoriteStation> getStations(@NonNull String listName);

    void saveStations(@NonNull String listName, @NonNull List<FavoriteStation> stations);

    void createList(@NonNull String name);

    boolean renameList(@NonNull String oldName, @NonNull String newName);

    boolean deleteList(@NonNull String name);
}
