package com.vlad805.fmradio.activity;

import android.app.PendingIntent;
import android.app.RecoverableSecurityException;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.MediaStore;
import android.widget.Toast;

import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.IntentSenderRequest;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.annotation.Nullable;
import androidx.appcompat.app.AlertDialog;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.app.NotificationManagerCompat;

import com.google.android.material.color.DynamicColors;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.service.recording.RecordingStorage;

import java.io.IOException;
import java.util.Collections;

public final class RecordingDeleteActivity extends AppCompatActivity {
    public static final int NOTIFICATION_ID = 1030;

    private static final String EXTRA_URI = "recording_uri";
    private static final String EXTRA_FILE_PATH = "recording_file_path";
    private static final String EXTRA_DISPLAY_NAME = "display_name";
    private static final String EXTRA_NOTIFICATION_TAG = "notification_tag";

    @Nullable
    private String mUri;
    @Nullable
    private String mFilePath;
    @Nullable
    private String mNotificationTag;
    private boolean mRetryDeleteOnConsent = false;

    private final ActivityResultLauncher<IntentSenderRequest> mDeleteConsentLauncher =
            registerForActivityResult(
                    new ActivityResultContracts.StartIntentSenderForResult(),
                    result -> {
                        if (result.getResultCode() == RESULT_OK) {
                            if (mRetryDeleteOnConsent) {
                                mRetryDeleteOnConsent = false;
                                performDelete(false);
                                return;
                            }

                            onDeleteSucceeded();
                        }

                        finish();
                    }
            );

    public static Intent createIntent(
            final Context context,
            final String uri,
            final String filePath,
            final String displayName,
            final String notificationTag
    ) {
        final String identity = uri != null ? uri : filePath;
        return new Intent(context, RecordingDeleteActivity.class)
                .setData(Uri.fromParts("rfm-recording", Integer.toHexString(identity.hashCode()), null))
                .putExtra(EXTRA_URI, uri)
                .putExtra(EXTRA_FILE_PATH, filePath)
                .putExtra(EXTRA_DISPLAY_NAME, displayName)
                .putExtra(EXTRA_NOTIFICATION_TAG, notificationTag);
    }

    @Override
    protected void onCreate(final Bundle savedInstanceState) {
        DynamicColors.applyToActivityIfAvailable(this);
        super.onCreate(savedInstanceState);

        final Intent intent = getIntent();
        mUri = intent.getStringExtra(EXTRA_URI);
        mFilePath = intent.getStringExtra(EXTRA_FILE_PATH);
        final String displayName = intent.getStringExtra(EXTRA_DISPLAY_NAME);
        mNotificationTag = intent.getStringExtra(EXTRA_NOTIFICATION_TAG);

        if (
                (mUri == null && mFilePath == null) ||
                displayName == null ||
                mNotificationTag == null
        ) {
            finish();
            return;
        }

        final AlertDialog dialog = new MaterialAlertDialogBuilder(this)
                .setTitle(R.string.record_delete_title)
                .setMessage(getString(R.string.record_delete_confirm, displayName))
                .setPositiveButton(R.string.record_delete_action, (ignored, button) -> performDelete(true))
                .setNegativeButton(android.R.string.cancel, (ignored, button) -> finish())
                .setOnCancelListener(ignored -> finish())
                .create();

        dialog.setCanceledOnTouchOutside(true);
        dialog.show();
    }

    private void performDelete(final boolean allowConsentPrompt) {
        try {
            if (!RecordingStorage.deletePublished(this, mUri, mFilePath)) {
                throw new IOException("Recording was not deleted");
            }

            onDeleteSucceeded();
            finish();
        } catch (final SecurityException securityError) {
            if (
                    allowConsentPrompt &&
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                    securityError instanceof RecoverableSecurityException &&
                    mUri != null
            ) {
                mRetryDeleteOnConsent = false;
                final PendingIntent pendingIntent = MediaStore.createDeleteRequest(
                        getContentResolver(),
                        Collections.singletonList(Uri.parse(mUri))
                );
                mDeleteConsentLauncher.launch(
                        new IntentSenderRequest.Builder(pendingIntent.getIntentSender()).build()
                );
                return;
            }

            if (
                    allowConsentPrompt &&
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
                    securityError instanceof RecoverableSecurityException
            ) {
                mRetryDeleteOnConsent = true;
                final RecoverableSecurityException rse = (RecoverableSecurityException) securityError;
                mDeleteConsentLauncher.launch(
                        new IntentSenderRequest.Builder(
                                rse.getUserAction().getActionIntent().getIntentSender()
                        ).build()
                );
                return;
            }

            Toast.makeText(this, R.string.record_delete_failed, Toast.LENGTH_LONG).show();
            finish();
        } catch (final IOException e) {
            Toast.makeText(this, R.string.record_delete_failed, Toast.LENGTH_LONG).show();
            finish();
        }
    }

    private void onDeleteSucceeded() {
        if (mNotificationTag != null) {
            NotificationManagerCompat.from(this).cancel(mNotificationTag, NOTIFICATION_ID);
        }

        Toast.makeText(this, R.string.record_delete_success, Toast.LENGTH_SHORT).show();
    }
}
