# Soft mute and common audio level

[FM basics](fundamentals.md) · [Stereo mode](stereo-blend.md) · [Gain measurements](../research/qualcomm-soft-mute.md)

Soft mute reduces the level of both channels when reception deteriorates. This can make interstation noise less intrusive. Hard mute suppresses output during an operation such as a scan. Stereo blending reduces the difference between channels and can leave their common signal intact. A mono receiver can still benefit from soft mute. User playback volume is a separate control.

## Current application behavior

RFM already has an independent [Soft Mute switch](../../app/src/main/res/xml/preferences.xml), [enabled by default](../../app/src/main/java/com/vlad805/fmradio/Storage.java). [PreferencesFragment](../../app/src/main/java/com/vlad805/fmradio/fragments/PreferencesFragment.java) disables it for a known unsupported driver. [NativeTunerController](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java) supplies the choice at startup and sends `set_soft_mute` for supported live changes. [TunerCommandFormat](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/TunerCommandFormat.java) applies capability checks when building requests.

| [Driver capability](../../app/src/main/java/com/vlad805/fmradio/enums/TunerDriver.java) | Implementation |
|---|---|
| Qualcomm HCI | [Receiver setup and live requests](../../fmbin-rs/src/backend/hci_qcom/mod.rs) use a two-byte command. |
| Qualcomm Iris and Richwave RTC6226 | [Shared V4L2 path](../../fmbin-rs/src/backend/v4l2_qcom/mod.rs) writes `V4L2_CTRL_SOFT_MUTE` as 0 or 1. Support for the ioctl alone cannot establish the gain response. |
| Samsung Exynos | RFM's operation is a no-op. The [studied S610 kernel](../backends/v4l2_exynos.md) has its own initialization and a disabled update path. |

## Qualcomm HCI

`SET_MUTE_MODE` (`0x4C05`) sends [HciFmMuteModeReq](../../fmbin-rs/src/backend/hci_qcom/protocol.rs) in the order `hard_mute, soft_mute`. Changing either setting requires sending both.

| Current hard-mute state | Soft mute enabled | Soft mute disabled |
|---|---|---|
| Ordinary reception | `00 01` | `00 00` |
| Muted scan | `03 01` | `03 00` |

Preserve the scan mute byte when changing the preference. Conversely, [apply_mute](../../fmbin-rs/src/backend/hci_qcom/tuner.rs) must preserve the requested soft setting across scan mute and unmute. The saved value describes intent. A successful command acknowledges the request. The [debug `soft_mute` byte](signal-metrics.md#station-debug) appears to indicate activity and can stay low throughout reception of a strong station with the preference enabled. Its timing and mapping to gain remain uncertain.

RFM reapplies soft mute on receiver enable. On the tested Poco, attenuation survived ordinary retuning but disappeared after disable and enable when automatic requests were suppressed. [Lifecycle evidence](../research/qualcomm-soft-mute.md#receiver-lifecycle) establishes behavior without reading a stored bit.

Reapply the desired choice after helper reconstruction too. On the same phone, [debug activity](../research/qualcomm-stereo-behavior.md#search-and-configuration-changes) remained consistent with the requested pair after seek, spacing changes and reapplying EU. Native scan resent the soft byte. These observations did not measure audio gain. AF transitions remain unverified.

## Playback safety

Disabling soft mute raised interstation noise by **approximately 17.5 dB** on this receiver. The effect persisted in forced mono and in a comparison without diagnostic polling. Samples approached the digital limits more often. Keep monitoring silent for noise tests, hold gain fixed and restore the requested settings before playback. The similarity to the range suggested by [NV tag 46](../research/qualcomm-nv.md#tag-46) leaves the gain law and the record's purpose unresolved.
