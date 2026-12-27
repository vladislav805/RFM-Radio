package com.vlad805.fmradio;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Handler;
import android.util.Log;
import androidx.annotation.NonNull;
import androidx.annotation.StringRes;
import androidx.core.os.ConfigurationCompat;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

/**
 * vlad805 (c) 2019
 */
public class Utils {
	private static final String SHELL_TAG = "rfm/shell";
	private static final long SHELL_TIMEOUT_MS = 15_000L;
	private static final String[] ROOT_BINARY_PATHS = {
			"/system/bin/su",
			"/system/xbin/su",
			"/sbin/su",
			"/su/bin/su",
			"/vendor/bin/su",
			"/data/local/bin/su",
			"/data/local/xbin/su",
			"/data/local/su"
	};

	/**
	 * Checks for an available su binary without executing it or requesting root access.
	 */
	public static boolean isRootEnvironmentAvailable() {
		final String path = System.getenv("PATH");
		if (path != null) {
			for (final String directory : path.split(":")) {
				if (isExecutableFile(new File(directory, "su"))) {
					return true;
				}
			}
		}

		for (final String binaryPath : ROOT_BINARY_PATHS) {
			if (isExecutableFile(new File(binaryPath))) {
				return true;
			}
		}

		return false;
	}

	private static boolean isExecutableFile(final File file) {
		return file.isFile() && file.canExecute();
	}

	/** Match the packaged ARM executable, including a 32-bit APK on a 64-bit device. */
	public static String determineArch() {
		return android.os.Process.is64Bit() ? "aarch64" : "armv7a";
	}

	/**
	 * Requests root access by executing {@code su -c id} without closing stdin prematurely,
	 * falling back to interactive {@link #runAsRoot(String)} if needed.
	 * @return true if root access was granted (exit code 0)
	 */
	public static boolean requestRootAccess() {
		Process process = null;

		try {
			process = new ProcessBuilder("su", "-c", "id").redirectErrorStream(true).start();
			final Process runningProcess = process;

			final Thread outputReader = new Thread(() -> {
				try (
					BufferedReader reader = new BufferedReader(
						new InputStreamReader(runningProcess.getInputStream())
					)
				) {
					String line;
					while ((line = reader.readLine()) != null) {
						Log.d(SHELL_TAG, line);
					}
				} catch (final IOException ignored) {
				}
			}, "RootProbeOutput");
			outputReader.setDaemon(true);
			outputReader.start();

			final long deadline = System.currentTimeMillis() + SHELL_TIMEOUT_MS;
			while (System.currentTimeMillis() < deadline) {
				try {
					final int exitCode = process.exitValue();
					outputReader.join(500L);
					return exitCode == 0;
				} catch (final IllegalThreadStateException ignored) {
					Thread.sleep(50L);
				}
			}

			Log.e(SHELL_TAG, "su -c id timed out");
			process.destroy();
		} catch (final InterruptedException e) {
			Thread.currentThread().interrupt();
			if (process != null) {
				process.destroy();
			}
		} catch (final IOException | SecurityException e) {
			Log.e(SHELL_TAG, "Failed to run su -c id", e);
		}

		return runAsRoot("id") == 0;
	}

	/**
	 * Performs a shell command with root privileges.
	 * @param command command to execute
	 * @return exit code
	 */
	public static int runAsRoot(final String command) {
		Process process = null;

		try {
			process = new ProcessBuilder("su").redirectErrorStream(true).start();

			final Process runningProcess = process;

			final Thread outputReader = new Thread(() -> {
				try (
					BufferedReader reader = new BufferedReader(
						new InputStreamReader(
							runningProcess.getInputStream()
						)
					)
				) {
					String line;

					while ((line = reader.readLine()) != null) {
						Log.d(SHELL_TAG, line);
					}
				} catch (final IOException e) {
					Log.d(SHELL_TAG, "Shell output stream closed", e);
				}
			}, "ShellOutput");

			outputReader.setDaemon(true);
			outputReader.start();

			try (DataOutputStream os = new DataOutputStream(process.getOutputStream())) {
				os.writeBytes(command + "\n");
				os.writeBytes("exit\n");
				os.flush();
			}

			final long deadline = System.currentTimeMillis() + SHELL_TIMEOUT_MS;

			while (System.currentTimeMillis() < deadline) {
				try {
					final int exitCode = process.exitValue();
					outputReader.join(500L);
					return exitCode;
				} catch (final IllegalThreadStateException ignored) {
					Thread.sleep(50L);
				}
			}

			Log.e(SHELL_TAG, "Shell command timed out: " + command);
			process.destroy();
		} catch (final InterruptedException e) {
			Thread.currentThread().interrupt();
			if (process != null) {
				process.destroy();
			}
			Log.e(SHELL_TAG, "Shell command interrupted: " + command, e);
		} catch (final IOException | SecurityException e) {
			Log.e(SHELL_TAG, "Failed to run shell command: " + command, e);
		}
		return -1;
	}

	public static void sleep(final int ms) {
		try {
			Thread.sleep(ms);
		} catch (final InterruptedException e) {
			Thread.currentThread().interrupt();
		}
	}

	public static int parseInt(final String s) {
		try {
			return Integer.parseInt(s);
		} catch (final NumberFormatException e) {
			return Integer.MAX_VALUE;
		}
	}

	public static String getMHz(final int kHz) {
		return getMHz(kHz, 1);
	}

	public static String getMHz(final int kHz, final int precision) {
		return String.format(Locale.ENGLISH, "%5." + precision + "f", kHz / 1000.);
	}

	public static String getTimeStringBySeconds(final long seconds) {
		double second = Math.floor(seconds % 60);
		double minute = Math.floor(seconds / 60f % 60f);
		long hour = Math.round(Math.floor(seconds / 60f / 60f % 60f));

		return (hour > 0 ? hour + ":" : "") + String.format(Locale.ENGLISH, "%02.0f:%02.0f", minute, second);
	}

	public static void alert(final Context context, final @StringRes int title, final @StringRes int content, final @StringRes int ok) {
		new com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
				.setTitle(title)
				.setMessage(content)
				.setCancelable(false)
				.setPositiveButton(ok, (dialog, which) -> dialog.cancel())
				.create()
				.show();
	}

	public interface FetchCallback {
		void onSuccess(JSONObject result);
		void onError(Throwable exception);
	}

	public static void fetch(final String url, final Handler handler, final FetchCallback callback) {
		new Thread(() -> {
			try {
				final JSONObject json = fetchJson(url);
				handler.post(() -> callback.onSuccess(json));
			} catch (final IOException | JSONException | IllegalArgumentException e) {
				handler.post(() -> callback.onError(e));
			}
		}, "FetchJson").start();
	}

	private static JSONObject fetchJson(final String url) throws IOException, JSONException {
		final HttpURLConnection connection = (HttpURLConnection) URI.create(url).toURL().openConnection();
		connection.setConnectTimeout(15_000);
		connection.setReadTimeout(10_000);

		try (
			BufferedReader reader = new BufferedReader(
					new InputStreamReader(connection.getInputStream(), StandardCharsets.UTF_8)
			)
		) {
			final StringBuilder body = new StringBuilder();
			String line;
			while ((line = reader.readLine()) != null) {
				body.append(line).append('\n');
			}

			return new JSONObject(body.toString());
		} finally {
			connection.disconnect();
		}
	}

	@NonNull
	public static String getLanguageCode(@NonNull final Context context) {
		final Locale locale = ConfigurationCompat
				.getLocales(context.getResources().getConfiguration())
				.get(0);
		return (locale != null ? locale : Locale.getDefault())
				.getLanguage()
				.toLowerCase(Locale.US);
	}

	public static void browseUrl(final Context context, @NonNull final String url) {
		final Intent intent = new Intent(Intent.ACTION_VIEW);
		intent.setData(Uri.parse(url));
		context.startActivity(intent);
	}
}
