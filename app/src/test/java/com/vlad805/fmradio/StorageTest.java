package com.vlad805.fmradio;

import android.content.SharedPreferences;

import androidx.annotation.Nullable;

import com.vlad805.fmradio.enums.AppTheme;
import com.vlad805.fmradio.enums.ButtonAction;
import com.vlad805.fmradio.enums.RdsCtDisplayMode;
import com.vlad805.fmradio.enums.RecordingFormat;
import com.vlad805.fmradio.enums.StereoMode;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.service.fm.implementation.NativeTunerController;

import org.junit.Before;
import org.junit.Test;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.Node;
import org.w3c.dom.NodeList;

import java.io.File;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

import javax.xml.parsers.DocumentBuilder;
import javax.xml.parsers.DocumentBuilderFactory;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

public class StorageTest {
    private static final String APP_NS = "http://schemas.android.com/apk/res-auto";
    private static final Set<String> NON_PERSISTED_XML_KEYS = Collections.unmodifiableSet(
            new HashSet<>(Arrays.asList(
                    "tuner_rds_description",
                    "recording_size_estimate",
                    "recording_path_description",
                    "diagnostics_description",
                    "pref_info_version",
                    "pref_diagnostics_save",
                    "pref_info_diagnostics",
                    "pref_diagnostics_preview",
                    "pref_about",
                    "app_language"
            ))
    );

    private InMemorySharedPreferences prefs;
    private Storage storage;

    @Test
    public void retiredPowerPreferenceCannotTriggerLiveCommands() {
        for (Boolean value : new Boolean[]{null, false, true}) {
            if (value != null) {
                prefs.edit().putBoolean("tuner_power_mode", value).apply();
            }

            assertFalse(NativeTunerController.isTunerPreferenceKey("tuner_power_mode"));
            assertEquals(Storage.Default.RDS_AUTO_AF, new Storage(prefs).isAutoAfEnabled());
        }
    }

    @Before
    public void setUp() {
        prefs = new InMemorySharedPreferences();
        storage = new Storage(prefs);
    }

    @Test
    public void parsePrefIntHandlesValidBlankAndInvalidStrings() {
        assertEquals(2, Storage.parsePrefInt("2", 1));
        assertEquals(0, Storage.parsePrefInt(" 0 ", 3));
        assertEquals(-5, Storage.parsePrefInt("-5", 1));
        assertEquals(1, Storage.parsePrefInt(null, 1));
        assertEquals(1, Storage.parsePrefInt("", 1));
        assertEquals(1, Storage.parsePrefInt("   ", 1));
        assertEquals(1, Storage.parsePrefInt("abc", 1));
        assertEquals(1, Storage.parsePrefInt("999999999999", 1));
    }

    @Test
    public void migratesStereoBooleanOnce() {
        prefs.edit().putBoolean("tuner_stereo", true).apply();
        assertEquals(StereoMode.AUTO, new Storage(prefs).getStereoMode());
        assertEquals("auto", prefs.getString(Storage.Key.TUNER_STEREO_MODE, null));
        prefs.edit().putBoolean("tuner_stereo", false).apply();
        assertEquals(StereoMode.AUTO, new Storage(prefs).getStereoMode());
        prefs.edit().remove(Storage.Key.TUNER_STEREO_MODE).apply();
        assertEquals(StereoMode.MONO, new Storage(prefs).getStereoMode());
        assertEquals("mono", prefs.getString(Storage.Key.TUNER_STEREO_MODE, null));
    }

    @Test
    public void stereoModeUsesStableStringsAndPreservesUnsupportedChoice() {
        prefs.edit().putBoolean("tuner_stereo", false).apply();
        assertEquals(StereoMode.AUTO, storage.getStereoMode());
        for (final String value : new String[]{"mono", "auto", "prefer_stereo"}) {
            storage.setStereoMode(StereoMode.fromPreferenceValue(value));
            assertEquals(value, prefs.getString(Storage.Key.TUNER_STEREO_MODE, null));
            assertEquals(value, new Storage(prefs).getStereoMode().getPreferenceValue());
        }
        assertEquals(StereoMode.AUTO, storage.getStereoMode().effectiveFor(TunerDriver.NONE));
        assertEquals(StereoMode.PREFER_STEREO, storage.getStereoMode().effectiveFor(TunerDriver.HCI_QCOM));
        prefs.edit().putString(Storage.Key.TUNER_STEREO_MODE, "invalid").apply();
        assertEquals(StereoMode.AUTO, storage.getStereoMode());
        prefs.edit().putBoolean(Storage.Key.TUNER_STEREO_MODE, false).apply();
        assertEquals(StereoMode.AUTO, storage.getStereoMode());
    }

    @Test
    public void validatesNonNegativeIntegers() {
        assertTrue(Storage.isValidNonNegativeInt("0"));
        assertTrue(Storage.isValidNonNegativeInt("1"));
        assertTrue(Storage.isValidNonNegativeInt(" 2 "));
        assertFalse(Storage.isValidNonNegativeInt("-1"));
        assertFalse(Storage.isValidNonNegativeInt(""));
        assertFalse(Storage.isValidNonNegativeInt("   "));
        assertFalse(Storage.isValidNonNegativeInt(null));
        assertFalse(Storage.isValidNonNegativeInt("abc"));
        assertFalse(Storage.isValidNonNegativeInt("999999999999"));
    }

    @Test
    public void typedGettersReturnExpectedDefaults() {
        assertEquals(Storage.Default.TUNER_REGION, storage.getRegion());
        assertEquals(Storage.Default.TUNER_SPACING, storage.getSpacing());
        assertEquals(Storage.Default.TUNER_STEREO_MODE, storage.getStereoMode());
        assertEquals(Storage.Default.TUNER_SOFT_MUTE, storage.isSoftMuteEnabled());
        assertEquals(Storage.Default.TUNER_NOTCH_FILTER, storage.getNotchFilter());
        assertEquals(Storage.Default.TUNER_SIGNAL_THRESHOLD, storage.getSignalThreshold());
        assertEquals(Storage.Default.TUNER_ANTENNA, storage.getAntenna());
        assertEquals(Storage.Default.AUDIO_STOP_ON_DISCONNECT, storage.isStopOnHeadsetDisconnect());
        assertEquals(Storage.Default.RDS_AUTO_AF, storage.isAutoAfEnabled());
        assertEquals(Storage.Default.RDS_CT_DISPLAY, storage.getRdsCtDisplayMode());

        assertEquals(Storage.Default.RECORDING_DIRECTORY, storage.getRecordingDirectory());
        assertEquals(Storage.Default.RECORDING_FILENAME, storage.getRecordingFilename());
        assertEquals(Storage.Default.RECORDING_FORMAT, storage.getRecordingFormat());
        assertEquals(Storage.Default.RECORDING_BITRATE_MP3, storage.getRecordingMp3BitrateKbps());
        assertEquals(Storage.Default.RECORDING_BITRATE_OPUS, storage.getRecordingOpusBitrateKbps());
        assertEquals(Storage.Default.RECORDING_CHANNELS, storage.getRecordingChannels());
        assertEquals(Storage.Default.RECORDING_PRE_ROLL_SECONDS, storage.getRecordingPreRollSeconds());
        assertEquals(Storage.Default.RECORDING_DISABLE_AUTO_AF, storage.isRecordingDisableAutoAfEnabled());
        assertEquals(Storage.Default.RECORDING_SHOW_NOTIFY, storage.isRecordingShowNotify());

        assertEquals(Storage.Default.APP_AUTO_STARTUP, storage.isAutoStartupEnabled());
        assertEquals(Storage.Default.APP_FAVORITES_COLUMNS, storage.getFavoritesColumns());
        assertEquals(Storage.Default.APP_THEME, storage.getAppTheme());
        assertEquals(Storage.Default.APP_BUTTON_ACTION, storage.getNotificationButtonAction());
        assertEquals(Storage.Default.APP_BUTTON_ACTION, storage.getWidgetButtonAction());
        assertEquals(Storage.Default.APP_BUTTON_ACTION, storage.getHeadsetButtonAction());
        assertEquals(Storage.Default.NOTIFICATION_SHOW_RDS, storage.isNotificationShowRds());
        assertEquals(Storage.Default.DIAGNOSTICS_LOGGING, storage.isDiagnosticLoggingEnabled());

        assertEquals(Storage.Default.LAST_FREQUENCY, storage.getLastFrequency());
        assertEquals("", storage.getDetectedBackend());
        assertEquals(Storage.Default.FAVORITES_LIST_CURRENT, storage.getCurrentFavoriteList());
        assertEquals(0, storage.getNativeBinaryVersion());
        assertEquals(0L, storage.getBinaryApkUpdateTime());
    }

    @Test
    public void preferencesXmlKeysAndDefaultsMatchStorage() throws Exception {
        final Map<String, String> strings = parseStringResources(
                resolveAppResource("src/main/res/values/strings.xml")
        );
        final Map<String, String> xmlDefaults = new LinkedHashMap<>();
        final Set<String> seenNonPersistedKeys = new HashSet<>();

        final Document prefsDoc = parseXml(resolveAppResource("src/main/res/xml/preferences.xml"));
        collectPreferenceDefaults(prefsDoc.getDocumentElement(), strings, xmlDefaults, seenNonPersistedKeys);

        assertEquals(
                "Expected non-persisted info preferences in preferences.xml",
                NON_PERSISTED_XML_KEYS,
                seenNonPersistedKeys
        );

        final Map<String, String> storageDefaults = new LinkedHashMap<>();
        storageDefaults.put(Storage.Key.TUNER_REGION, String.valueOf(storage.getRegion()));
        storageDefaults.put(Storage.Key.TUNER_SPACING, String.valueOf(storage.getSpacing()));
        storageDefaults.put(Storage.Key.TUNER_STEREO_MODE, storage.getStereoMode().getPreferenceValue());
        storageDefaults.put(Storage.Key.TUNER_SOFT_MUTE, String.valueOf(storage.isSoftMuteEnabled()));
        storageDefaults.put(Storage.Key.TUNER_NOTCH_FILTER, String.valueOf(storage.getNotchFilter()));
        storageDefaults.put(Storage.Key.AUDIO_STOP_ON_DISCONNECT, String.valueOf(storage.isStopOnHeadsetDisconnect()));
        storageDefaults.put(Storage.Key.TUNER_SIGNAL_THRESHOLD, storage.getSignalThreshold());
        storageDefaults.put(Storage.Key.TUNER_ANTENNA, String.valueOf(storage.getAntenna()));
        storageDefaults.put(Storage.Key.RDS_AUTO_AF, String.valueOf(storage.isAutoAfEnabled()));
        storageDefaults.put(Storage.Key.RDS_CT_DISPLAY, storage.getRdsCtDisplayMode().getPreferenceValue());
        storageDefaults.put(Storage.Key.RECORDING_DIRECTORY, storage.getRecordingDirectory());
        storageDefaults.put(Storage.Key.RECORDING_FILENAME, storage.getRecordingFilename());
        storageDefaults.put(Storage.Key.RECORDING_FORMAT, storage.getRecordingFormat().getPreferenceValue());
        storageDefaults.put(
                Storage.Key.RECORDING_BITRATE_MP3,
                String.valueOf(storage.getRecordingMp3BitrateKbps())
        );
        storageDefaults.put(
                Storage.Key.RECORDING_BITRATE_OPUS,
                String.valueOf(storage.getRecordingOpusBitrateKbps())
        );
        storageDefaults.put(
                Storage.Key.RECORDING_CHANNELS,
                String.valueOf(storage.getRecordingChannels())
        );
        storageDefaults.put(
                Storage.Key.RECORDING_PRE_ROLL_SECONDS,
                String.valueOf(storage.getRecordingPreRollSeconds())
        );
        storageDefaults.put(
                Storage.Key.RECORDING_DISABLE_AUTO_AF,
                String.valueOf(storage.isRecordingDisableAutoAfEnabled())
        );
        storageDefaults.put(Storage.Key.RECORDING_SHOW_NOTIFY, String.valueOf(storage.isRecordingShowNotify()));
        storageDefaults.put(Storage.Key.APP_AUTO_STARTUP, String.valueOf(storage.isAutoStartupEnabled()));
        storageDefaults.put(Storage.Key.APP_FAVORITES_COLUMNS, String.valueOf(storage.getFavoritesColumns()));
        storageDefaults.put(Storage.Key.APP_THEME, storage.getAppTheme().getPreferenceValue());
        storageDefaults.put(
                Storage.Key.APP_BUTTON_NOTIFICATION,
                storage.getNotificationButtonAction().getPreferenceValue()
        );
        storageDefaults.put(
                Storage.Key.APP_BUTTON_WIDGET,
                storage.getWidgetButtonAction().getPreferenceValue()
        );
        storageDefaults.put(
                Storage.Key.APP_BUTTON_HEADSET,
                storage.getHeadsetButtonAction().getPreferenceValue()
        );
        storageDefaults.put(Storage.Key.NOTIFICATION_SHOW_RDS, String.valueOf(storage.isNotificationShowRds()));
        storageDefaults.put(
                Storage.Key.DIAGNOSTICS_LOGGING,
                String.valueOf(storage.isDiagnosticLoggingEnabled())
        );

        assertEquals(
                "Persisted keys in preferences.xml must match Storage.Key.*",
                storageDefaults.keySet(),
                xmlDefaults.keySet()
        );
        for (final Map.Entry<String, String> entry : storageDefaults.entrySet()) {
            assertEquals(
                    "Default value mismatch between Storage and preferences.xml for key '" + entry.getKey() + "'",
                    entry.getValue(),
                    xmlDefaults.get(entry.getKey())
            );
        }
    }

    @Test
    public void uiBoundPreferencesReadStringAndBooleanValuesSafely() {
        // AndroidX ListPreference / EditTextPreference persist numeric options as Strings.
        prefs.edit()
                .putString(Storage.Key.TUNER_REGION, "4")
                .putString(Storage.Key.TUNER_SPACING, "1")
                .putString(Storage.Key.TUNER_STEREO_MODE, "mono")
                .putBoolean(Storage.Key.TUNER_SOFT_MUTE, false)
                .putString(Storage.Key.TUNER_NOTCH_FILTER, "2")
                .putString(Storage.Key.TUNER_ANTENNA, " 1 ")
                .putBoolean(Storage.Key.RDS_AUTO_AF, true)
                .putString(Storage.Key.RDS_CT_DISPLAY, RdsCtDisplayMode.FULL.getPreferenceValue())
                .putString(Storage.Key.RECORDING_DIRECTORY, "custom/{year}")
                .putString(Storage.Key.RECORDING_FILENAME, "rec-{frequency}")
                .putString(Storage.Key.RECORDING_FORMAT, RecordingFormat.OPUS.getPreferenceValue())
                .putString(Storage.Key.RECORDING_BITRATE_MP3, "320")
                .putString(Storage.Key.RECORDING_BITRATE_OPUS, "64")
                .putString(Storage.Key.RECORDING_CHANNELS, "1")
                .putString(Storage.Key.RECORDING_PRE_ROLL_SECONDS, "15")
                .putBoolean(Storage.Key.RECORDING_DISABLE_AUTO_AF, false)
                .putBoolean(Storage.Key.RECORDING_SHOW_NOTIFY, false)
                .putBoolean(Storage.Key.APP_AUTO_STARTUP, true)
                .putString(Storage.Key.APP_FAVORITES_COLUMNS, "2")
                .putString(Storage.Key.APP_THEME, AppTheme.DARK.getPreferenceValue())
                .putString(Storage.Key.APP_BUTTON_NOTIFICATION, ButtonAction.STEP.getPreferenceValue())
                .putString(Storage.Key.APP_BUTTON_WIDGET, ButtonAction.FAVORITES.getPreferenceValue())
                .putString(Storage.Key.APP_BUTTON_HEADSET, ButtonAction.SEEK.getPreferenceValue())
                .putBoolean(Storage.Key.NOTIFICATION_SHOW_RDS, false)
                .putBoolean(Storage.Key.DIAGNOSTICS_LOGGING, true)
                .apply();

        assertEquals(4, storage.getRegion());
        assertEquals(1, storage.getSpacing());
        assertEquals(StereoMode.MONO, storage.getStereoMode());
        assertFalse(storage.isSoftMuteEnabled());
        assertEquals(2, storage.getNotchFilter());
        assertEquals(1, storage.getAntenna());
        assertTrue(storage.isAutoAfEnabled());
        assertEquals(RdsCtDisplayMode.FULL, storage.getRdsCtDisplayMode());

        assertEquals("custom/{year}", storage.getRecordingDirectory());
        assertEquals("rec-{frequency}", storage.getRecordingFilename());
        assertEquals(RecordingFormat.OPUS, storage.getRecordingFormat());
        assertEquals(320, storage.getRecordingMp3BitrateKbps());
        assertEquals(64, storage.getRecordingOpusBitrateKbps());
        assertEquals(1, storage.getRecordingChannels());
        assertEquals(15, storage.getRecordingPreRollSeconds());
        assertFalse(storage.isRecordingDisableAutoAfEnabled());
        assertFalse(storage.isRecordingShowNotify());

        assertTrue(storage.isAutoStartupEnabled());
        assertEquals(2, storage.getFavoritesColumns());
        assertEquals(AppTheme.DARK, storage.getAppTheme());
        assertEquals(ButtonAction.STEP, storage.getNotificationButtonAction());
        assertEquals(ButtonAction.FAVORITES, storage.getWidgetButtonAction());
        assertEquals(ButtonAction.SEEK, storage.getHeadsetButtonAction());
        assertFalse(storage.isNotificationShowRds());
        assertTrue(storage.isDiagnosticLoggingEnabled());

        // setRegion must persist as String so AndroidX ListPreference never throws ClassCastException.
        storage.setRegion(2);
        assertEquals("2", prefs.getString(Storage.Key.TUNER_REGION, null));
        assertEquals(2, storage.getRegion());
    }

    @Test
    public void uiBoundGettersRecoverSafelyFromMalformedOrMismatchedTypes() {
        prefs.edit().putString(Storage.Key.TUNER_ANTENNA, "").apply();
        assertEquals(Storage.Default.TUNER_ANTENNA, storage.getAntenna());

        prefs.edit().putString(Storage.Key.TUNER_ANTENNA, "bad").apply();
        assertEquals(Storage.Default.TUNER_ANTENNA, storage.getAntenna());

        prefs.edit().putInt(Storage.Key.TUNER_REGION, 3).apply();
        assertEquals(3, storage.getRegion());

        prefs.edit().putBoolean(Storage.Key.TUNER_SPACING, true).apply();
        assertEquals(Storage.Default.TUNER_SPACING, storage.getSpacing());

        // Storing a String "true" under a boolean key whose default is false must fall back to false.
        prefs.edit().putString(Storage.Key.RDS_AUTO_AF, "true").apply();
        assertFalse(storage.isAutoAfEnabled());
    }

    @Test
    public void internalNativeTypesRoundTripAndGuardTypeMismatches() {
        storage.setLastFrequency(101500);
        assertEquals(101500, prefs.getInt(Storage.KEY_LAST_FREQUENCY, 0));
        assertEquals(101500, storage.getLastFrequency());

        storage.setNativeBinaryVersion(900);
        assertEquals(900, prefs.getInt(Storage.KEY_BINARY_VERSION_NATIVE, 0));
        assertEquals(900, storage.getNativeBinaryVersion());

        storage.setBinaryApkUpdateTime(1730000000000L);
        assertEquals(1730000000000L, prefs.getLong(Storage.KEY_BINARY_APK_UPDATE_TIME, 0L));
        assertEquals(1730000000000L, storage.getBinaryApkUpdateTime());

        storage.setDetectedBackend("V4L2_EXYNOS");
        assertEquals("V4L2_EXYNOS", storage.getDetectedBackend());

        storage.setCurrentFavoriteList("rock");
        assertEquals("rock", storage.getCurrentFavoriteList());

        // Mismatched types do not throw ClassCastException.
        prefs.edit().putString(Storage.KEY_LAST_FREQUENCY, "99800").apply();
        assertEquals(99800, storage.getLastFrequency());

        prefs.edit().putBoolean(Storage.KEY_LAST_FREQUENCY, false).apply();
        assertEquals(Storage.Default.LAST_FREQUENCY, storage.getLastFrequency());

        prefs.edit().putString(Storage.KEY_BINARY_APK_UPDATE_TIME, "bad").apply();
        assertEquals(0L, storage.getBinaryApkUpdateTime());

        prefs.edit().putInt(Storage.KEY_DETECTED_BACKEND, 123).apply();
        assertEquals("", storage.getDetectedBackend());

        prefs.edit().putInt(Storage.KEY_FAVORITES_LIST_CURRENT, 456).apply();
        assertEquals(Storage.Default.FAVORITES_LIST_CURRENT, storage.getCurrentFavoriteList());
    }

    @Test
    public void buttonActionFromPreferenceValueNormalizesAndFallsBackToSeek() {
        assertEquals(ButtonAction.STEP, ButtonAction.fromPreferenceValue("step"));
        assertEquals(ButtonAction.STEP, ButtonAction.fromPreferenceValue(" STEP "));
        assertEquals(ButtonAction.SEEK, ButtonAction.fromPreferenceValue("seek"));
        assertEquals(ButtonAction.FAVORITES, ButtonAction.fromPreferenceValue("Favorites"));
        assertEquals(ButtonAction.SEEK, ButtonAction.fromPreferenceValue(null));
        assertEquals(ButtonAction.SEEK, ButtonAction.fromPreferenceValue("unknown"));
    }

    @Test
    public void identifiesTunerPreferenceKeysForServiceListenerFiltering() {
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_REGION));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_SPACING));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_STEREO_MODE));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_SOFT_MUTE));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_NOTCH_FILTER));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.TUNER_ANTENNA));
        assertTrue(NativeTunerController.isTunerPreferenceKey(Storage.Key.RDS_AUTO_AF));

        // Internal and non-tuner keys must not trigger setupTunerByPreferences.
        assertFalse(NativeTunerController.isTunerPreferenceKey(null));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.KEY_LAST_FREQUENCY));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.KEY_DETECTED_BACKEND));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.KEY_BINARY_VERSION_NATIVE));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.KEY_BINARY_APK_UPDATE_TIME));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.KEY_FAVORITES_LIST_CURRENT));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.RECORDING_PRE_ROLL_SECONDS));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.AUDIO_STOP_ON_DISCONNECT));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.RECORDING_FORMAT));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.NOTIFICATION_SHOW_RDS));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.APP_FAVORITES_COLUMNS));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.APP_THEME));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.APP_BUTTON_NOTIFICATION));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.APP_BUTTON_WIDGET));
        assertFalse(NativeTunerController.isTunerPreferenceKey(Storage.Key.APP_BUTTON_HEADSET));
    }

    private static File resolveAppResource(final String relativePath) {
        final File fromModule = new File(relativePath);
        if (fromModule.isFile()) {
            return fromModule;
        }
        final File fromRoot = new File("app", relativePath);
        if (fromRoot.isFile()) {
            return fromRoot;
        }
        throw new AssertionError("Cannot locate resource file: " + relativePath
                + " (cwd=" + new File(".").getAbsolutePath() + ")");
    }

    private static Document parseXml(final File file) throws Exception {
        final DocumentBuilderFactory factory = DocumentBuilderFactory.newInstance();
        factory.setNamespaceAware(true);
        final DocumentBuilder builder = factory.newDocumentBuilder();
        return builder.parse(file);
    }

    private static Map<String, String> parseStringResources(final File stringsXml) throws Exception {
        final Document doc = parseXml(stringsXml);
        final NodeList nodes = doc.getElementsByTagName("string");
        final Map<String, String> strings = new HashMap<>();
        for (int i = 0; i < nodes.getLength(); i++) {
            final Element el = (Element) nodes.item(i);
            final String name = el.getAttribute("name");
            if (!name.isEmpty()) {
                strings.put(name, el.getTextContent());
            }
        }
        return strings;
    }

    private static void collectPreferenceDefaults(
            final Element parent,
            final Map<String, String> strings,
            final Map<String, String> xmlDefaults,
            final Set<String> seenNonPersistedKeys
    ) {
        final NodeList children = parent.getChildNodes();
        for (int i = 0; i < children.getLength(); i++) {
            final Node node = children.item(i);
            if (node.getNodeType() != Node.ELEMENT_NODE) {
                continue;
            }
            final Element el = (Element) node;
            final String tag = el.getLocalName();
            if ("PreferenceCategory".equals(tag) || "PreferenceScreen".equals(tag)) {
                collectPreferenceDefaults(el, strings, xmlDefaults, seenNonPersistedKeys);
                continue;
            }

            final String key = el.getAttributeNS(APP_NS, "key");
            assertFalse("Preference element <" + tag + "> is missing app:key", key.isEmpty());

            if (NON_PERSISTED_XML_KEYS.contains(key)) {
                seenNonPersistedKeys.add(key);
                continue;
            }

            final String rawDefault = el.getAttributeNS(APP_NS, "defaultValue");
            assertFalse("Persisted preference '" + key + "' is missing app:defaultValue", rawDefault.isEmpty());

            final String resolvedDefault;
            if (rawDefault.startsWith("@string/")) {
                final String stringName = rawDefault.substring("@string/".length());
                resolvedDefault = strings.get(stringName);
                assertNotNull("Unresolved string reference '" + rawDefault + "' for key '" + key + "'", resolvedDefault);
            } else {
                resolvedDefault = rawDefault;
            }

            assertFalse("Duplicate key in preferences.xml: " + key, xmlDefaults.containsKey(key));
            xmlDefaults.put(key, resolvedDefault);
        }
    }

    /** Minimal SharedPreferences fake mirroring Android's ClassCastException semantics. */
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
            return new InMemoryEditor(values);
        }

        @Override
        public void registerOnSharedPreferenceChangeListener(final OnSharedPreferenceChangeListener listener) {}

        @Override
        public void unregisterOnSharedPreferenceChangeListener(final OnSharedPreferenceChangeListener listener) {}
    }

    private static final class InMemoryEditor implements SharedPreferences.Editor {
        private final Map<String, Object> target;
        private final Map<String, Object> staged = new HashMap<>();
        private final Set<String> removals = new HashSet<>();
        private boolean clear = false;

        InMemoryEditor(final Map<String, Object> target) {
            this.target = target;
        }

        @Override
        public SharedPreferences.Editor putString(final String key, @Nullable final String value) {
            staged.put(key, value);
            return this;
        }

        @Override
        public SharedPreferences.Editor putStringSet(final String key, @Nullable final Set<String> values) {
            staged.put(key, values != null ? new HashSet<>(values) : null);
            return this;
        }

        @Override
        public SharedPreferences.Editor putInt(final String key, final int value) {
            staged.put(key, value);
            return this;
        }

        @Override
        public SharedPreferences.Editor putLong(final String key, final long value) {
            staged.put(key, value);
            return this;
        }

        @Override
        public SharedPreferences.Editor putFloat(final String key, final float value) {
            staged.put(key, value);
            return this;
        }

        @Override
        public SharedPreferences.Editor putBoolean(final String key, final boolean value) {
            staged.put(key, value);
            return this;
        }

        @Override
        public SharedPreferences.Editor remove(final String key) {
            removals.add(key);
            return this;
        }

        @Override
        public SharedPreferences.Editor clear() {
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
                target.clear();
            }
            for (final String key : removals) {
                target.remove(key);
            }
            for (final Map.Entry<String, Object> entry : staged.entrySet()) {
                if (entry.getValue() == null) {
                    target.remove(entry.getKey());
                } else {
                    target.put(entry.getKey(), entry.getValue());
                }
            }
        }
    }
}
