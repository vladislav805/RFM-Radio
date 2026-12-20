package com.vlad805.fmradio.helper;

import android.content.Context;
import android.os.Build;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;

import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.enums.TunerDriver;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.io.IOException;
import java.util.Locale;

public final class TunerDriverDetector {
    private static final String SYSFS_RADIO0_NAME_PATH = "/sys/class/video4linux/radio0/name";

    private TunerDriverDetector() {}

    public static TunerDriver getTunerDriver() {
        String name = readV4l2DriverName();
        try {
            final String link = Os.readlink("/sys/class/video4linux/radio0/device/driver");
            if (isRtc6226DriverName(link) || isQualcommV4l2DriverName(link) || isSamsungS610DriverName(link)) {
                name = link;
            }
        } catch (ErrnoException | SecurityException ignored) {
            // The root probe resolves inaccessible sysfs entries.
        }
        return classifyTunerDriver(name, hasDevRadio0(), hasFmHciLibrary(), hasMediaTekReceiver());
    }

    private static boolean hasMediaTekReceiver() {
        try {
            if (!OsConstants.S_ISCHR(Os.lstat("/dev/fm").st_mode)) {
                return false;
            }
            if (Build.HARDWARE.toLowerCase(Locale.US).matches("mt[0-9].*")) {
                return true;
            }
            final String[] modules = new File("/sys/module").list();
            if (modules != null) {
                for (String module : modules) {
                    if (module.startsWith("fmradio_drv") || module.equals("mtk_fm")) {
                        return true;
                    }
                }
            }
        } catch (ErrnoException | SecurityException ignored) {
            // Unprivileged detection is provisional.
        }
        return false;
    }

    public static boolean isDeviceSupported() {
        return getTunerDriver() != TunerDriver.NONE;
    }

    /**
     * Resolves the active TunerDriver, preferring the persisted backend token
     * reported by NativeTunerController when sysfs cannot be read directly
     * from the unprivileged app process (for example under SELinux or before
     * fmbin launches).
     */
    public static TunerDriver getTunerDriver(final Context context) {
        if (context != null) {
            final String stored = Storage.get(context).getDetectedBackend();
            if (!stored.isEmpty()) {
                if ("HAL_HELIUM".equals(stored)) {
                    return TunerDriver.HCI_QCOM;
                }
                try {
                    final TunerDriver persisted = TunerDriver.valueOf(stored);
                    if (persisted != TunerDriver.NONE) {
                        return persisted;
                    }
                } catch (IllegalArgumentException ignored) {
                }
            }
        }
        return getTunerDriver();
    }

    public static boolean hasDevRadio0() {
        return new File("/dev/radio0").exists();
    }

    /**
     * Allowlist check mirroring native detect_backend_kind(): Qualcomm
     * V4L2 driver families ("iris", "tavarua") are treated as compatible.
     */
    public static boolean isQualcommV4l2DriverName(final String name) {
        if (name == null) {
            return false;
        }
        final String normalized = name.trim().toLowerCase(Locale.US);
        if (normalized.isEmpty()) {
            return false;
        }
        return (
                normalized.contains("iris") ||
                normalized.contains("tavarua")
        );
    }

    /** Matches Richwave RTC6226 FM driver name ("rtc6226"), mirroring native. */
    public static boolean isRtc6226DriverName(final String name) {
        if (name == null) {
            return false;
        }
        return name.trim().toLowerCase(Locale.US).contains("rtc6226");
    }

    /** Matches Samsung Exynos S610 FM driver name ("s610-radio"), mirroring native. */
    public static boolean isSamsungS610DriverName(final String name) {
        if (name == null) {
            return false;
        }
        return name.trim().toLowerCase(Locale.US).contains("s610");
    }

    /**
     * Maps the native ready handshake "backend" token to the active TunerDriver,
     * returning null if absent, "none", or unrecognized so callers keep fallback.
     */
    public static TunerDriver fromNativeBackend(final String backend) {
        if (backend == null) {
            return null;
        }
        switch (backend.trim().toLowerCase(Locale.US)) {
            case "v4l2_qcom":
                return TunerDriver.V4L2_QCOM;
            case "v4l2_rtc6226":
                return TunerDriver.V4L2_RTC6226;
            case "v4l2_exynos":
                return TunerDriver.V4L2_EXYNOS;
            case "mediatek":
                return TunerDriver.MEDIATEK;
            case "hci_qcom":
            case "hal_helium":
                return TunerDriver.HCI_QCOM;
            default:
                return null;
        }
    }

    /**
     * Resolves the active backend from the provisional unprivileged guess and the
     * native ready handshake token. A recognized token overrides the guess, an
     * explicit "none" resolves to NONE, and an absent or unknown token preserves
     * the provisional guess.
     */
    public static TunerDriver resolveNativeBackend(
            final TunerDriver detectedDriver,
            final String reportedBackend
    ) {
        final TunerDriver fallback = detectedDriver != null ? detectedDriver : TunerDriver.NONE;
        if (reportedBackend == null) {
            return fallback;
        }
        final String normalized = reportedBackend.trim().toLowerCase(Locale.US);

        if (normalized.isEmpty()) {
            return fallback;
        }

        if ("none".equals(normalized)) {
            return TunerDriver.NONE;
        }

        final TunerDriver parsed = fromNativeBackend(normalized);

        return parsed != null ? parsed : fallback;
    }

    /**
     * Classifies the active backend from optional sysfs driver name, /dev/radio0
     * presence, and libfm-hci.so presence. Null v4l2DriverName represents an absent
     * or unreadable sysfs node (e.g. under SELinux in the unprivileged app process).
     */
    static TunerDriver classifyTunerDriver(
            final String v4l2DriverName,
            final boolean hasDevRadio0,
            final boolean hasFmHciLibrary
    ) {
        return classifyTunerDriver(v4l2DriverName, hasDevRadio0, hasFmHciLibrary, false);
    }

    static TunerDriver classifyTunerDriver(
            final String v4l2DriverName, final boolean hasDevRadio0,
            final boolean hasFmHciLibrary, final boolean mediaTek
    ) {
        if (v4l2DriverName != null) {
            if (hasDevRadio0 && isRtc6226DriverName(v4l2DriverName)) {
                return TunerDriver.V4L2_RTC6226;
            }
            if (hasDevRadio0 && isQualcommV4l2DriverName(v4l2DriverName)) {
                return TunerDriver.V4L2_QCOM;
            }
            if (hasDevRadio0 && isSamsungS610DriverName(v4l2DriverName)) {
                return TunerDriver.V4L2_EXYNOS;
            }
        }

        if (mediaTek) {
            return TunerDriver.MEDIATEK;
        }
        if (v4l2DriverName == null && hasDevRadio0) {
            return TunerDriver.V4L2_QCOM;
        }

        return hasFmHciLibrary ? TunerDriver.HCI_QCOM : TunerDriver.NONE;
    }

    private static String readV4l2DriverName() {
        return readV4l2DriverName(new File(SYSFS_RADIO0_NAME_PATH));
    }

    static String readV4l2DriverName(final File sysfsFile) {
        try {
            if (!sysfsFile.exists()) {
                return null;
            }

            try (BufferedReader reader = new BufferedReader(new FileReader(sysfsFile))) {
                final String line = reader.readLine();
                return line != null ? line.trim() : "";
            }
        } catch (IOException | SecurityException ignored) {
            // SELinux may deny sysfs access to the unprivileged app process; treat
            // read/access failure as absent so the root native helper decides.
            return null;
        }
    }

    private static final String[] FM_HCI_PATHS = {
            "/system_ext/lib64/libfm-hci.so",
            "/system_ext/lib/libfm-hci.so",
            "/vendor/lib64/libfm-hci.so",
            "/vendor/lib/libfm-hci.so",
            "/system/vendor/lib64/libfm-hci.so",
            "/system/vendor/lib/libfm-hci.so",
            "/odm/lib64/libfm-hci.so",
            "/odm/lib/libfm-hci.so",
            "/system/lib64/libfm-hci.so",
            "/system/lib/libfm-hci.so"
    };

    private static boolean hasFmHciLibrary() {
        for (final String path : FM_HCI_PATHS) {
            if (new File(path).exists()) {
                return true;
            }
        }

        return false;
    }
}
