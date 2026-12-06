package com.vlad805.fmradio.service.recording;

import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;
import androidx.annotation.Nullable;
import com.vlad805.fmradio.C;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.helper.RecordSchemaHelper;
import com.vlad805.fmradio.service.fm.RecordError;

import java.io.File;
import java.io.IOException;
import java.util.Locale;

public final class RecordingStorage {
    private static final String ROOT_DIRECTORY = "RFM-Recordings";

    private RecordingStorage() {}

    /** Android 9 and older need direct file access to write recordings into Music. */
    public static boolean requiresStoragePermission(final Context context) {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.Q;
    }

    /** Formats a live preview of the published recording path using the same sanitization rules as recording. */
    @Nullable
    public static String formatDisplayPathPreview(
            final String directoryTemplate,
            final String filenameTemplate,
            final int kHz,
            final int format
    ) {
        final String extension;
        switch (format) {
            case C.RecordFormat.MP3_128:
            case C.RecordFormat.MP3_192:
                extension = "mp3";
                break;
            case C.RecordFormat.OPUS_96:
                extension = "opus";
                break;
            case C.RecordFormat.WAV:
            default:
                extension = "wav";
                break;
        }

        try {
            final String relativeDirectory = sanitizeRelativeDirectory(
                    RecordSchemaHelper.prepareString(directoryTemplate != null ? directoryTemplate : "", kHz)
            );
            final String displayName = sanitizeFilename(
                    RecordSchemaHelper.prepareString(filenameTemplate != null ? filenameTemplate : "", kHz)
            ) + "." + extension;
            return buildDisplayPath(relativeDirectory, displayName);
        } catch (final RecordError ignored) {
            return null;
        }
    }

    public static RecordingTarget create(
            final Context context,
            final int kHz,
            final String extension,
            final String mimeType
    ) throws RecordError {
        final Storage storage = Storage.get(context);
        final String relativeDirectory = sanitizeRelativeDirectory(RecordSchemaHelper.prepareString(
                storage.getRecordingDirectory(),
                kHz
        ));
        final String displayName = sanitizeFilename(RecordSchemaHelper.prepareString(
                storage.getRecordingFilename(),
                kHz
        )) + "." + extension;

        final File temporaryFile = createTemporaryFile(context, extension);
        final String displayPath = buildDisplayPath(relativeDirectory, displayName);

        // Android 10+ exposes public media through MediaStore, so the temp file is copied there
        // only after recording has finished. Older versions still publish into Music via File I/O.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            return new RecordingTarget(
                    context.getContentResolver(),
                    temporaryFile,
                    null,
                    buildMediaStoreRelativePath(relativeDirectory),
                    displayName,
                    mimeType,
                    displayPath
            );
        }

        return new RecordingTarget(
                null,
                temporaryFile,
                buildLegacyFile(relativeDirectory, displayName),
                null,
                displayName,
                mimeType,
                displayPath
        );
    }

    public static boolean deletePublished(
            final Context context,
            final String uriValue,
            final String filePath
    ) throws IOException {
        try {
            if (uriValue != null) {
                final Uri uri = Uri.parse(uriValue);

                if (!"content".equals(uri.getScheme()) || !MediaStore.AUTHORITY.equals(uri.getAuthority())) {
                    throw new IOException("Unexpected recording URI");
                }

                if (context.getContentResolver().delete(uri, null, null) > 0) {
                    return true;
                }
                // A companion may already have been removed by a file manager, or
                // this may be a retry after only one of the two deletes succeeded.
                try (
                        Cursor cursor = context.getContentResolver().query(uri, new String[]{MediaStore.MediaColumns._ID}, null, null, null)
                ) {
                    return cursor != null && !cursor.moveToFirst();
                }
            }

            if (filePath == null) {
                throw new IOException("Recording location is missing");
            }

            final File root = new File(
                    Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC),
                    ROOT_DIRECTORY
            );
            final File recording = new File(filePath);

            if (!isFileInsideDirectory(root, recording)) {
                throw new IOException("Recording path is outside the recording directory");
            }

            if (!recording.exists()) {
                return true;
            }

            if (!recording.isFile()) {
                throw new IOException("Recording path is not a file");
            }

            return recording.delete();
        } catch (final SecurityException e) {
            throw new IOException("Recording cannot be deleted", e);
        }
    }

    static boolean isFileInsideDirectory(final File directory, final File file) throws IOException {
        final String directoryPath = directory.getCanonicalPath() + File.separator;
        return file.getCanonicalPath().startsWith(directoryPath);
    }

    /**
     * Creates a temporary local file used as the live recording target while audio is being written.
     */
    private static File createTemporaryFile(final Context context, final String extension) throws RecordError {
        final File cacheDir = new File(context.getCacheDir(), "recordings");

        if (!cacheDir.exists() && !cacheDir.mkdirs()) {
            throw new RecordError("Cannot create temporary recording directory");
        }

        try {
            return File.createTempFile("rfm-recording-", "." + extension, cacheDir);
        } catch (IOException e) {
            throw new RecordError("Cannot create temporary recording file");
        }
    }

    /**
     * Builds the final public file path for pre-Android 10 devices that still write directly into Music.
     */
    private static File buildLegacyFile(final String relativeDirectory, final String displayName) {
        final File root = new File(
                Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC),
                ROOT_DIRECTORY
        );
        final File directory = relativeDirectory.isEmpty() ? root : new File(root, relativeDirectory);
        return new File(directory, displayName);
    }

    /**
     * Returns the relative MediaStore path inside shared Music storage, including the app root directory.
     */
    private static String buildMediaStoreRelativePath(final String relativeDirectory) {
        final StringBuilder builder = new StringBuilder(Environment.DIRECTORY_MUSIC)
                .append('/')
                .append(ROOT_DIRECTORY)
                .append('/');

        if (!relativeDirectory.isEmpty()) {
            builder.append(relativeDirectory).append('/');
        }

        return builder.toString();
    }

    /**
     * Builds the human-readable final location that is shown to the app/UI for the saved recording.
     */
    private static String buildDisplayPath(final String relativeDirectory, final String displayName) {
        return relativeDirectory.isEmpty()
                ? String.format(Locale.US, "%s/%s", ROOT_DIRECTORY, displayName)
                : String.format(Locale.US, "%s/%s/%s", ROOT_DIRECTORY, relativeDirectory, displayName);
    }

    /**
     * Normalizes the user-provided relative directory template and rejects attempts to escape the root directory.
     */
    private static String sanitizeRelativeDirectory(final String relativeDirectory) throws RecordError {
        final String[] parts = relativeDirectory
                .replace('\\', '/')
                .split("/");

        final StringBuilder builder = new StringBuilder();

        for (final String rawPart : parts) {
            final String part = rawPart.trim();

            if (part.isEmpty() || ".".equals(part)) {
                continue;
            }

            if ("..".equals(part)) {
                throw new RecordError("Recording path must stay inside Music/" + ROOT_DIRECTORY);
            }

            if (builder.length() > 0) {
                builder.append('/');
            }

            builder.append(part);
        }

        return builder.toString();
    }

    /**
     * Validates the generated filename so it can be safely published as a single media file name.
     */
    private static String sanitizeFilename(final String filename) throws RecordError {
        final String value = filename.trim();

        if (value.isEmpty()) {
            throw new RecordError("Recording filename cannot be empty");
        }

        if (value.contains("/") || value.contains("\\") || value.contains("..")) {
            throw new RecordError("Recording filename contains forbidden characters");
        }

        return value;
    }
}
