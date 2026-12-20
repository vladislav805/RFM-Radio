# Experimental MediaTek receiver

The built-in FM receiver uses `/dev/fm`. No phone has been verified with this implementation yet. The kernel sources and host fakes establish the expected byte layouts and control flow. They cannot establish tuning accuracy, RF sensitivity or audible output.

## Evidence and assumptions

The [W0n9 port and notes](https://github.com/W0n9/RFM-Radio/tree/b9fb399b8e1776b56853a5461f291fcc544fc059) report results on Redmi Note 9 5G (cannon, MT6853 + MT6631, MIUI Android 12). They informed the 10 kHz tuning and search units, decoded RDS prefix, experimental CQI floor and privileged FM audio route. The [RevampedFMRadio JNI](https://github.com/iusmac/RevampedFMRadio/tree/b720c515b1bdb81544cce1b67188496a04ffd0a6/jni/fmr) uses 100 kHz tuning and different units for seeking. It assumes platform integration.

References for `fm_module.c`, `fm_main.c`, `fm_ioctl.h` and `fm_rds.h` include [sprout](https://github.com/varunchitre15/android_kernel_mediatek_sprout/tree/HEAD/drivers/misc/mediatek/fmradio), [Jiayu S3](https://github.com/LoliTeam/android_kernel_jiayu_s3_h560/tree/HEAD/drivers/misc/mediatek/fmradio), [MT6763](https://github.com/HelloVolla/android_kernel_volla_mt6763/tree/HEAD/drivers/misc/mediatek/connectivity/fmradio) and [MT6768](https://github.com/Redmi-MT6768/android_kernel_xiaomi_mt6768/tree/HEAD/drivers/misc/mediatek/connectivity/fmradio). OEM modules can differ.

* Passive detection uses the character node plus platform, module or chip evidence. No model list. `init` opens the node and queries GETCHIPID. A zero ID before power-up is possible. Only a read-only query tries the unusual value-size request family after ENOTTY, EINVAL or EPERM. The request size and allocated buffer length are independent. Prefer native-width fmbin because compat handlers may rewrite requests incorrectly.
* `enable` checks IS_FM_POWERED_UP and refuses an active receiver. The first POWERUP receives one aligned, writable eight-byte buffer valid under both layouts. The low byte at offset 4 also specifies deemphasis. The temporary channel must fit the configured raster. Standard Japan ends at 90 MHz. Europe with 200 kHz spacing has no compatible candidate and returns ERR_MTK_PROBE_GRID.
* Scalar zero SETMONOSTERO success suggests six-byte tuning and 100 kHz units. Only EFAULT permits one retry with a pointer to zero. Success suggests eight-byte tuning with deemphasis and 10 kHz units. These are hypotheses. The observed correlation held across 27 source trees, including two MT6763 trees lacking legacy tune conversion. Other errors abort startup. Never send a pointer as a generic fallback. A 50 kHz grid on the legacy path returns ERR_MTK_SPACING. The chosen convention lives only in the open session.
* Forced mono, the final tuning command and optional RDS precede audio. Only the requested station reaches the event sink. Changing emphasis on the eight-byte path requires a power cycle using the known layout because sampled drivers consume deemphasis in POWERUP.
* Seek and scan use SOFT_MUTE_TUNE in 10 kHz units with a driver validity check and raw CQI floor of −235. GETRSSI is a separate raw metric. Search budgets 200 ms per channel plus 1 s, seek budgets 60 s. A worker checks commands between probes. Cancellation restores the starting frequency without publishing results. Disable powers down directly. SIGUSR1 can interrupt a sleeping read but cannot guarantee recovery from an uninterruptible vendor ioctl.
* Decoded RDS accepts complete 688- or 824-byte packets only. The latter is a candidate based on a userspace header. PI, ECC-derived country, PTY, PS, RT and AF lists are event-gated. No automatic AF switching, stereo pilot reporting, antenna control, notch, low power, threshold setting, spectrum, Bluetooth or recording.
* Audio uses the installed APK's MediaTekPatch entry point under su. A single FM_TUNER patch targets wired headphones/headset or speaker. No force-use changes or global patch cleanup. EOF releases the helper's patch. Hidden API access, HAL support for a single sink, volume and the need for a headset as antenna vary by ROM.

## Volunteer verification

Start with cannon, then a confirmed six-byte receiver and MT6763. Enable diagnostic logging before launch and export the archive from settings. Include firmware, headset type and known local broadcasts. Check `drv/mediatek`, `mediatek/` and `rfm/audio` separately. The initial scalar EFAULT followed by a successful pointer request is expected on newer drivers.

1. Cold boot and run onboarding. Confirm detection alone leaves FM off. Try starting with the stock FM app already playing. Check that the existing session continues.
2. Start at 100 kHz spacing. Compare requested and heard stations on two known frequencies. Confirm no temporary channel appears in history. Try mono, auto, band edges and restart.
3. Check both seek directions, full search, cancellation, shutdown mid-scan, station restoration and mute recovery. Compare the results with the stock app.
4. Capture PI, PS, RT and AF on known stations. Check that changing frequencies clears old fields. Report read lengths for missing RDS.
5. Check wired and speaker sound, volume, plug/unplug, a call, another app taking focus, repeated start/stop and killing the app. Check for leaked patches, residual audio and inability to restart the stock FM app.
