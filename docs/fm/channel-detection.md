# How a receiver qualifies a channel

[Signal fields](signal-metrics.md) · [Receiver configuration](../backends/hci_qcom.md#receiver-configuration) · [Search evidence](../research/qualcomm-search-behavior.md)

A signal can be audible at several nearby tuning steps. The receiver must decide whether to stop, which step best represents the station and whether a previous stop belongs to the same transmission. These are separate decisions. A permissive stop rule can retain weak stations while also finding noise and shoulders of adjacent stations. A strict rule can miss a wanted service.

| Observation | What it contributes | Where it fails |
|---|---|---|
| Received signal strength indicator (RSSI) or vendor RMSSI | Received level compared with a strength threshold | A strong interferer raises power too. Scales vary by hardware. |
| Signal-to-interference-plus-noise ratio (SINR) | Estimate of wanted signal relative to interference and noise | Receiver estimates depend on conditions and sampling time. |
| Detector window | Tests whether a value lies between configured bounds | A center can fall outside and noise can fall inside. |
| Pilot indication | Evidence compatible with FM stereo synchronization | Mono programming, weak reception and decodable neighbors complicate attribution. |
| Radio Data System (RDS) sync and Programme Identification (PI) | Repeated PI supports a station identity | Sync takes time. Some services lack RDS. PI can be shared across frequencies. |

A **seek** typically stops at the next qualifying channel in a direction. A **hardware scan** collects candidates across a band. A software sweep can instead tune every grid step, allow settling and compare neighboring readings. Grid spacing determines which offsets are sampled. A quick first read can disagree with the same receiver after acquisition. Keep confirmed frequency and timestamps beside every value.

## Qualcomm channel thresholds

RFM's [HCI tuner](../../fmbin-rs/src/backend/hci_qcom/tuner.rs) first sends a signal level with `SET_SIGNAL_THRESHOLD` (`0x4C08`). A separate best-effort update reads `GET_CH_DET_THRESHOLD` (`0x4C18`, no arguments), checks success and decodes at least four bytes. It substitutes only the preset SINR threshold and sends the four bytes with `SET_CH_DET_THRESHOLD` (`0x4C17`). A successful level update can coexist with a skipped or failed detector update.

| Offset after status | [Helium field](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L463-L469) | Meaning | Example byte | Decimal |
|---:|---|---|---:|---:|
| 0 | `sinr` | SINR threshold | `03` | 3 |
| 1 | `sinr_samples` | SINR sample count | `0A` | 10 |
| 2 | `low_th` | Detection low threshold | `6D` | 109 |
| 3 | `high_th` | Detection high threshold | `73` | 115 |

The Poco returned `0F 08 01 18 4C 00 03 0A 6D 73`. The last four bytes give an interval with midpoint 112. Its [read history](../research/qualcomm-channel-detector.md#configuration-and-thresholds) documents one setup. Read the actual settings on each device. The sample count gives no sampling period. [Helium opcodes](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L245-L246) and [0–255 bounds](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L72-L75) complement the [Rust serializer](../../fmbin-rs/src/backend/hci_qcom/protocol.rs). Rust stores all four fields as `i8` and casts back to `u8`. This preserves octets, but ordering a bound above 127 as a signed integer would corrupt comparisons.

## Historical Iris validity test

The [Iris driver](https://github.com/LineageOS/android_kernel_oneplus_msm8996/blob/b2a6b3b561067a4de54a0d60524659cb99bdcd3b/drivers/media/radio/radio-iris.c#L4727-L4765) handles `V4L2_CID_PRIVATE_VALID_CHANNEL` by fetching and validating the channel thresholds, retrieving station SINR, then requesting station debug parameters. It assigns `in_det_out` to `intf_det_out` and evaluates the following condition.

```c
if ((sinr >= sinr_th) &&
    (intf_det_out >= intf_det_low_th) &&
    (intf_det_out <= intf_det_high_th))
    radio->is_station_valid = VALID_CHANNEL;
```

The other branch marks the channel invalid. Both limits are inclusive. [Iris getters](https://github.com/LineageOS/android_kernel_oneplus_msm8996/blob/b2a6b3b561067a4de54a0d60524659cb99bdcd3b/drivers/media/radio/radio-iris.c#L3542-L3556) connect the private threshold controls to the same fields. [Spirit2 diagnostic comments](https://github.com/mikereidis/spirit2_free/blob/71911f76ad310afe94e70bfc8b3c8b82ce62ac5e/jni/tnr/tnr_qcv.c#L659-L714) record the same 109 and 115 limits with a different SINR threshold of 7. That agreement across generations supports investigating this interval.

The code establishes the behavior of one [Iris V4L2](../backends/v4l2_qcom.md) control. The modern HCI controller's internal seek and scan decisions remain hidden. [Poco search comparisons](../research/qualcomm-search-behavior.md) include listed seek results outside the measured interval and weak stations lost under proposed filters. Keep native search and log the [detector sources](signal-metrics.md#detector-observations) separately. Use distance from the observed midpoint as a candidate feature for validation, without automatic rejection or frequency correction.

## Sensitivity presets

The [Android entries](../../app/src/main/res/values/arrays.xml#L41-L53) describe sensitivity. The stored name describes the weakest intended station. [Storage](../../app/src/main/java/com/vlad805/fmradio/Storage.java) defaults to `weak`. [Command formatting](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/TunerCommandFormat.java#L38-L51) also maps missing or unknown names to that value. These [native constants](../../fmbin-rs/src/radio/config.rs#L50-L97) are requests on different hardware scales.

| UI sensitivity | Preset | Qualcomm level | SINR threshold | RTC6226 RSSI dBµV | S610 RSSI dBm |
|---|---|---:|---:|---:|---:|
|Maximum|very_weak|0|0|4|−105|
|High (default)|weak|1|3|8|−100|
|Medium|strong|2|8|16|−96|
|Low|very_strong|3|16|24|−90|

[Qualcomm V4L2 and RTC6226](../../fmbin-rs/src/backend/v4l2_qcom/mod.rs#L590-L627) use their respective controls. [S610](../../fmbin-rs/src/backend/v4l2_exynos/mod.rs#L520-L536) sends the signed setting as a byte. On HCI, verify the level with diagnostic [GET_SIGNAL_THRESHOLD](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal_cmds.c#L68-L76) (`0x4C09`) separately from the four channel detection bytes. Production requires the primary `0x4C08` write to succeed. Its secondary SINR write can silently fail or be skipped. Review error reporting independently of threshold selection.

[NativeTunerController](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java#L574-L605) reapplies a nondefault selection after successful enable. The helper applies its default at startup. [Preset evidence](../research/qualcomm-search-behavior.md#sensitivity-comparison) shows that the event-time SINR alone cannot reconstruct acceptance. Sensitivity is independent of [Soft Mute](soft-mute.md) and of the choice between seek and scan.

## Identity and center selection

PI identifies a programme service. Several transmitters or neighboring tune points may yield the same identity. Associate messages with the confirmed tune and reception time. Cached values, repeated updates and missing RDS all limit what can be inferred. Use PI to group candidates and separate signal evidence to rank possible centers. See [adjacent reception](../research/qualcomm-search-behavior.md#programme-identity-on-neighboring-channels).
