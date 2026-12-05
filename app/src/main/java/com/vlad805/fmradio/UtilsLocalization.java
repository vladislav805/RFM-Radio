package com.vlad805.fmradio;

import android.content.Context;

import com.vlad805.fmradio.preferences.BandUtils;

import java.util.Locale;

public class UtilsLocalization {
    public static String getProgramType(final Context context, final int pty, final int region) {
        if (context == null || pty <= 0) {
            return "";
        }

        final int arrayResId = region == BandUtils.BAND_US
                ? R.array.rbds_program_types
                : R.array.rds_program_types;
        final String[] names = context.getResources().getStringArray(arrayResId);

        return pty < names.length ? names[pty] : "";
    }

    public static String formatRdsCountry(final String country) {
        if (country == null) {
            return "";
        }

        final String upper = country.trim().toUpperCase(Locale.ROOT);
        if (upper.length() != 2) {
            return country;
        }

        final char first = upper.charAt(0);
        final char second = upper.charAt(1);
        if (first < 'A' || first > 'Z' || second < 'A' || second > 'Z') {
            return country;
        }

        // Unicode regional indicators start at U+1F1E6 for A.
        final int regionalIndicatorA = 0x1F1E6;

        return new StringBuilder(7)
                .append(upper)
                .append('\u00A0')
                .appendCodePoint(regionalIndicatorA + (first - 'A'))
                .appendCodePoint(regionalIndicatorA + (second - 'A'))
                .toString();
    }
}
