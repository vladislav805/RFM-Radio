# Qualcomm stereo mode and signal blending

[FM basics](fundamentals.md) · [Receiver](../backends/hci_qcom.md) · [Evidence and exceptions](../research/qualcomm-stereo-behavior.md)

## Read the four bytes independently

A receiver can narrow the stereo image by reducing the difference between channels when reception deteriorates. This can suppress noise at the cost of spatial detail. See [how blending works](fundamentals.md).

RFM [set_stereo](../../fmbin-rs/src/backend/hci_qcom/mod.rs) converts a Boolean preference to `SET_STEREO_MODE` (`0x4C06`). For `set_stereo 1` the first wire byte is **0**. For `set_stereo 0` it is **1**. See the [Helium structure](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L374-L379), [Helium sender](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal_cmds.c#L277-L291) and [Iris structure](https://android.googlesource.com/kernel/msm/+/254332cac02452764e4f8a7757dd5d3e64e8d84e/include/uapi/media/radio-iris.h#272).

| Byte | Field | Evidence |
|---:|---|---|
|0|`stereo_mode`|0 permits stereo decoding. 1 yielded effective mono in hardware tests.|
|1|`sig_blend`|1 permits signal-dependent blending. 0 strongly reduced prolonged narrowing on some signals.|
|2|`intf_blend`|Historical Iris code identifies interference blending. Trigger and effect on this Helium generation remain uncertain.|
|3|`most_switch`|Both 0 and 1 appear in source. The name alone cannot establish a mono/stereo switching policy or polarity.|

## Configuration by purpose

| Mode | Payload in wire order | Scope |
|---|---|---|
| Automatic (`auto`) | `00 01 00 00` | Current RFM default and public Helium baseline |
| Prefer stereo (`prefer_stereo`) | `00 00 00 00` | Tested HCI alternative, unavailable through the Boolean preference |
| Mono (`mono`) | `01 01 00 00` | Current RFM mono choice |
| Legacy Iris default | `00 01 01 01` | Historical reference |
| Legacy Iris laboratory configuration | `00 00 01 01` | Research only |

The [isolated-field comparison](../research/qualcomm-stereo-behavior.md#request-key) records all tested combinations. Status zero acknowledges that particular request. It cannot establish persistence, a valid range for other values or a specific audio effect. RFM reapplies stereo on enable. On the tested receiver, [automatic narrowing survived retunes](../research/qualcomm-stereo-behavior.md#receiver-lifecycle) and disappeared across disable and enable without reapplication. There was no direct mode readback. Reapply the desired choice after helper reconstruction as well.

[Debug-only checks](../research/qualcomm-stereo-behavior.md#search-and-configuration-changes) found consistent blend activity after seek, spacing changes, reapplying EU and a full scan without a new stereo request. They did not measure PCM width or test AF. Check the actual host traffic because the application can reapply preferences independently of the native operation.

Disabling signal blending reduced long intervals of identical channels on some signals. Short collapses remained. The setting cannot generate missing difference information from a mono programme or repair degraded decoding. A larger [Side signal](fundamentals.md) can include more hiss. Keep the requested mode separate from [reported stereo](signal-metrics.md). [V4L2 backends](../backends/README.md) have their own controls and status sources.

## How the historical evidence fits together

- The [2011 Qualcomm Iris change](https://android.googlesource.com/kernel/msm/+/0ffb5d65b7783fd60f08272d68362272ed3de88b) identifies soft mute, signal blending and interference blending. Its initialization sets the three stereo-related flags ON. The [later caller](https://github.com/LineageOS/android_kernel_oneplus_msm8996/blob/b2a6b3b561067a4de54a0d60524659cb99bdcd3b/drivers/media/radio/radio-iris.c#L5377-L5401) uses a parameter for the first of those flags. [CTRL_ON](https://github.com/LineageOS/android_kernel_oneplus_msm8996/blob/b2a6b3b561067a4de54a0d60524659cb99bdcd3b/include/uapi/media/radio-iris.h#L724-L759) is 1. The [sender](https://github.com/LineageOS/android_kernel_oneplus_msm8996/blob/b2a6b3b561067a4de54a0d60524659cb99bdcd3b/drivers/media/radio/radio-iris.c#L887-L902) sends the structure in order.
- In [2013](https://github.com/LineageOS/android_kernel_lge_msm8974/commit/8ec3c6fad1aa144e617b2ddb8a8d0824ef842ca8), Qualcomm recorded laboratory stereo separation failures and added a module parameter to turn off signal blending. Leaving the other fields in place produces the laboratory configuration. This supplies a test precedent. The commit provides no numerical performance guarantee.
- The [2016 Helium change](https://github.com/LineageOS/android_hardware_qcom_fm/commit/7259ed56c1948473a3945bb5cef0fad608571b72) uses 1, 0, 0 after the mode. [Helium](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L1595-L1601) and [commonsys](https://github.com/crdroidandroid/android_vendor_qcom_opensource_fm-commonsys/blob/0b9ae4a8fd308ed44811b8bf84f68fc6e428a296/helium/radio_helium_hal.c#L1652-L1658) show the same default.
- [FmReceiver.setStereoMode](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/qcom/fmradio/FmReceiver.java#L1390-L1414) passes the user's choice through [FmRxControls](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/qcom/fmradio/FmRxControls.java#L553-L566). The [header aliases](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L830-L839) include `IOC_MON_STR` and `IOC_INTF_BLND`. No `IOC_MOST*` or `IOC_MONO*` definition in the examined Iris and Helium headers defines the last field's effect. SINR and interference-related thresholds do not resolve it.

## Preference and backend support

Check the [storage getter](../../app/src/main/java/com/vlad805/fmradio/Storage.java) and [native request](../../fmbin-rs/src/backend/hci_qcom/mod.rs) together. In the Boolean implementation here, `tuner_stereo=true` selects Automatic and false selects Mono. The identifiers above describe the three-choice implementation in revision `131b3615af57e374dee40b83ed13da6f8bd446ff`. There, only `HCI_QCOM` offers Prefer stereo. For an unknown or unsupported driver that choice resolves to Automatic. Preserve both saved Boolean meanings when moving between implementations. [Qualcomm V4L2 and RTC6226](../backends/v4l2_qcom.md) and [Samsung S610](../backends/v4l2_exynos.md) use driver-specific stereo/mono controls.

Automatic retains the Helium noise protection. Prefer stereo changes only byte 1, accepting potentially more hiss in exchange for less narrowing. Mono changes only byte 0 from Automatic, keeping the known baseline for the other fields. [Soft Mute](soft-mute.md) controls common gain independently.

Neither later flag has a separate user control. Six settled interference indications occurred with both blend requests active, including examples with each value of `most_switch`. That does not prove a dependency. No repeatable change in switching, reported status or listening quality justified a fourth choice. Keeping both zero preserves the Helium baseline. The [decoded filter](../research/qualcomm-nv.md#controller-code-and-delegation) cannot resolve either field. Independently selectable bytes need not control independent algorithms.
