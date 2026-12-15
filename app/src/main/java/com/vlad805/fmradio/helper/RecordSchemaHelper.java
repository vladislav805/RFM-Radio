package com.vlad805.fmradio.helper;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import java.util.ArrayList;
import java.util.Calendar;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Expands recording directory and filename templates using fixed-width {@code {...}} placeholders.
 */
public final class RecordSchemaHelper {
	public static final String DEFAULT_PI = "0000";
	public static final String[] DIRECTORY_PLACEHOLDERS = {
			"{year}",
			"{month}",
			"{date}",
			"{hour}",
			"{minute}",
			"{second}",
			"{frequency}",
			"{pi}"
	};
	public static final String[] FILENAME_PLACEHOLDERS = {
			"{year}",
			"{month}",
			"{date}",
			"{hour}",
			"{minute}",
			"{second}",
			"{frequency}",
			"{pi}",
			"{counter}"
	};

	public static final class TemplateToken {
		public final int start;
		public final int end;
		@NonNull
		public final String raw;
		public final boolean valid;

		TemplateToken(final int start, final int end, @NonNull final String raw, final boolean valid) {
			this.start = start;
			this.end = end;
			this.raw = raw;
			this.valid = valid;
		}
	}

	private static final Pattern PLACEHOLDER_PATTERN = Pattern.compile(
			"\\{(year|month|date|hour|minute|second|frequency|pi|counter)\\}",
			Pattern.CASE_INSENSITIVE
	);
	private static final Pattern VALID_PI_PATTERN = Pattern.compile("^[0-9A-F]{4}$");

	private RecordSchemaHelper() {}

	public static boolean isValidPlaceholderToken(@Nullable final String token) {
		return token != null && PLACEHOLDER_PATTERN.matcher(token).matches();
	}

	public static boolean usesCounter(@Nullable final String template) {
		if (template == null || template.isEmpty()) {
			return false;
		}

		final Matcher matcher = PLACEHOLDER_PATTERN.matcher(template);

		while (matcher.find()) {
			final String token = matcher.group(1);

			if (token != null && "counter".equalsIgnoreCase(token)) {
				return true;
			}
		}

		return false;
	}

	/**
	 * Parses all {@code {...}} placeholder tokens and stray/unclosed braces with exact character spans.
	 */
	@NonNull
	public static List<TemplateToken> parseTokens(@Nullable final String template) {
		if (template == null || template.isEmpty()) {
			return Collections.emptyList();
		}

		final List<TemplateToken> tokens = new ArrayList<>();
		final int length = template.length();
		int index = 0;

		while (index < length) {
			final char ch = template.charAt(index);

			if (ch == '}') {
				tokens.add(new TemplateToken(index, index + 1, "}", false));
				index++;
				continue;
			}

			if (ch == '{') {
				final int close = template.indexOf('}', index + 1);
				final int nestedOpen = template.indexOf('{', index + 1);

				if (close < 0) {
					tokens.add(new TemplateToken(index, length, template.substring(index), false));
					break;
				}

				if (nestedOpen >= 0 && nestedOpen < close) {
					tokens.add(new TemplateToken(index, nestedOpen, template.substring(index, nestedOpen + 1), false));
					index = nestedOpen;
					continue;
				}

				final String token = template.substring(index, close + 1);
				tokens.add(new TemplateToken(index, close + 1, token, isValidPlaceholderToken(token)));
				index = close + 1;
				continue;
			}

			index++;
		}

		return tokens;
	}

	/**
	 * Returns the first unknown or malformed {@code {...}} placeholder in {@code template},
	 * or {@code null} when every brace belongs to a supported placeholder.
	 */
	@Nullable
	public static String findInvalidPlaceholder(@Nullable final String template) {
		for (final TemplateToken token : parseTokens(template)) {
			if (!token.valid) {
				return token.raw;
			}
		}

		return null;
	}

	@NonNull
	public static String formatFrequency(final int kHz, final boolean is50KhzSpacing) {
		final int safeKhz = Math.max(0, kHz);

		if (is50KhzSpacing) {
			return String.format(Locale.US, "%05d", safeKhz / 10);
		}

		return String.format(Locale.US, "%04d", safeKhz / 100);
	}

	@NonNull
	public static String normalizePi(@Nullable final String pi) {
		if (pi == null) {
			return DEFAULT_PI;
		}

		final String normalized = pi.trim().toUpperCase(Locale.US);

		if (VALID_PI_PATTERN.matcher(normalized).matches()) {
			return normalized;
		}

		return DEFAULT_PI;
	}

	@NonNull
	public static String prepareString(
			@Nullable final String schema,
			final int kHz,
			final boolean is50KhzSpacing,
			@Nullable final String pi,
			final int counter
	) {
		return prepareString(schema, kHz, is50KhzSpacing, pi, counter, Calendar.getInstance());
	}

	@NonNull
	static String prepareString(
			@Nullable final String schema,
			final int kHz,
			final boolean is50KhzSpacing,
			@Nullable final String pi,
			final int counter,
			@NonNull final Calendar cal
	) {
		if (schema == null || schema.isEmpty()) {
			return "";
		}

		final Map<String, String> values = new HashMap<>();
		values.put("year", String.format(Locale.US, "%04d", cal.get(Calendar.YEAR)));
		values.put("month", String.format(Locale.US, "%02d", cal.get(Calendar.MONTH) + 1));
		values.put("date", String.format(Locale.US, "%02d", cal.get(Calendar.DAY_OF_MONTH)));
		values.put("hour", String.format(Locale.US, "%02d", cal.get(Calendar.HOUR_OF_DAY)));
		values.put("minute", String.format(Locale.US, "%02d", cal.get(Calendar.MINUTE)));
		values.put("second", String.format(Locale.US, "%02d", cal.get(Calendar.SECOND)));
		values.put("frequency", formatFrequency(kHz, is50KhzSpacing));
		values.put("pi", normalizePi(pi));
		values.put("counter", String.format(Locale.US, "%03d", Math.max(1, counter)));

		final Matcher matcher = PLACEHOLDER_PATTERN.matcher(schema);
		final StringBuffer result = new StringBuffer();

		while (matcher.find()) {
			final String key = matcher.group(1);
			final String replacement = key != null ? values.get(key.toLowerCase(Locale.US)) : null;

			if (replacement != null) {
				matcher.appendReplacement(result, Matcher.quoteReplacement(replacement));
			}
		}

		matcher.appendTail(result);
		return result.toString();
	}

	/**
	 * Scans existing filenames in the target directory and returns {@code maxCounter + 1}
	 * (starting from {@code 1}) for templates containing {@code {counter}}.
	 */
	public static int computeNextCounter(
			@Nullable final String filenameTemplate,
			@Nullable final Collection<String> existingFilenames
	) {
		if (!usesCounter(filenameTemplate) || existingFilenames == null || existingFilenames.isEmpty()) {
			return 1;
		}

		final Pattern pattern = buildCounterMatchPattern(filenameTemplate);
		int maxCounter = 0;

		for (final String existing : existingFilenames) {
			if (existing == null || existing.isEmpty()) {
				continue;
			}

			final String baseName = stripExtension(existing.trim());
			final Matcher matcher = pattern.matcher(baseName);

			if (!matcher.matches()) {
				continue;
			}

			for (int group = 1; group <= matcher.groupCount(); group++) {
				final String digits = matcher.group(group);

				if (digits == null) {
					continue;
				}

				try {
					final int parsed = Integer.parseInt(digits);

					if (parsed > maxCounter) {
						maxCounter = parsed;
					}
				} catch (final NumberFormatException ignored) {
				}
			}
		}

		return maxCounter + 1;
	}

	@NonNull
	private static Pattern buildCounterMatchPattern(@NonNull final String template) {
		final Matcher matcher = PLACEHOLDER_PATTERN.matcher(template);
		final StringBuilder regex = new StringBuilder("^");
		int lastEnd = 0;

		while (matcher.find()) {
			if (matcher.start() > lastEnd) {
				regex.append(Pattern.quote(template.substring(lastEnd, matcher.start())));
			}

			final String token = matcher.group(1);
			final String lower = token != null ? token.toLowerCase(Locale.US) : "";

			switch (lower) {
				case "counter":
					regex.append("(\\d+)");
					break;

				case "year":
					regex.append("\\d{4}");
					break;

				case "month":
				case "date":
				case "hour":
				case "minute":
				case "second":
					regex.append("\\d{2}");
					break;

				case "frequency":
					regex.append("\\d{4,5}");
					break;

				case "pi":
					regex.append("[0-9A-Fa-f]{4}");
					break;

				default:
					regex.append(Pattern.quote(matcher.group(0)));
					break;
			}

			lastEnd = matcher.end();
		}

		if (lastEnd < template.length()) {
			regex.append(Pattern.quote(template.substring(lastEnd)));
		}

		regex.append('$');
		return Pattern.compile(regex.toString());
	}

	@NonNull
	private static String stripExtension(@NonNull final String filename) {
		final int dot = filename.lastIndexOf('.');

		if (dot > 0) {
			return filename.substring(0, dot);
		}

		return filename;
	}
}
