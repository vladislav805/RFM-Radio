# hci_qcom · from fmbin to the controller

[Backend guide](README.md) · [Stereo requests](../fm/stereo-blend.md) · [Diagnostics](../fm/signal-metrics.md) · [NV evidence](../research/qualcomm-nv.md)

## Which component owns what?

**Verified on the Poco X3 Pro (vayu).** Neither `/dev/radio0` nor a separate AIDL FM service was observed. The live helper's process maps contained `/system_ext/lib64/libfm-hci.so` (ELF build ID `16a1552aa0e9082069c4801b82c8a25a`) and the FM HIDL interface. The installed `fm_helium.so` was absent from those maps. RFM constructs its own commands.

The service inventory placed `vendor.qti.hardware.fm@1.0::IFmHci/default` inside `android.hardware.bluetooth@1.0-service-qti`. Its mapped `/vendor/lib64/hw/vendor.qti.hardware.fm@1.0-impl.so` (build ID `8a83b7ff95a6ac14e50a927a6c993603`) forwards `sendHciCommand` through the Bluetooth data handler. Sharing a transport service with Bluetooth does not imply Bluetooth audio playback. [The HAL route](../fm/audio-routing.md) is a separate observation.

```mermaid
sequenceDiagram
    participant A as Android FMService
    participant H as Rust fmbin
    participant T as libfm-hci
    participant V as Vendor HIDL service
    participant C as FM controller
    A->>H: Start session and request receiver settings
    H->>T: init with callbacks
    T->>V: IFmHci initialize
    H->>T: transmit command
    T->>V: sendHciCommand
    V->>C: controller request
    C-->>V: response or notification
    V-->>T: hciEventReceived
    T-->>H: RX callback
    H-->>H: match opcode or dispatch event
    H-->>A: Response or partial state update
```

The [public transport](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/fm_hci/fm_hci.cpp#L499-L590) models the HIDL interface. Other builds can implement a different transport behind the C ABI. [ffi.rs](../../fmbin-rs/src/backend/hci_qcom/ffi.rs) tries library paths and resolves `fm_hci_init`, `fm_hci_transmit` and `fm_hci_close`. Preserve the non-null `hal` context, callback lifetime and C allocator. A successful enqueue transfers ownership of the command allocated with `calloc`. Free only a rejected packet on the Rust side. Callback parsing must stay bounds checked even when release panic handling aborts.

The [Android service](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java) owns user intent, playback and recording. The helper serializes receiver requests on the Host Controller Interface (HCI). Android source establishes the order of bytes delivered to the transport. It cannot show which controller routine consumes them, whether that routine remembers them or how the audio changes.

On the controller side, startup can supply a **patch** (executable overrides) and **NV** (nonvolatile configuration records). The [Cherokee patch](../research/qualcomm-nv.md#controller-code-and-delegation) handles selected requests and calls outside its own image. Resident firmware in read-only memory (ROM) is one possible destination. Dedicated digital signal processing (DSP) hardware could also participate in decoding. Neither the complete dispatcher nor the split of stereo processing between components has been established.

## Packets and state

[protocol.rs](../../fmbin-rs/src/backend/hci_qcom/protocol.rs) packs six group bits and ten command bits as `(OGF << 10) | (OCF & 0x03ff)`. At this boundary a TX packet has a little-endian u16 opcode, u8 parameter count and the parameters. RX has a u8 event code and u8 parameter count. Event `0F` (Command Complete) starts with credits, little-endian opcode and status. Event `10` (Command Status) starts with status, credits and little-endian opcode. Inspect the event type before indexing.

| Operation | Opcode | Completion logic |
|---|---:|---|
| Enable / disable | `4C01` / `4C02` | Enable waits for completion. Disable can remain pending while the caller starts shutdown. |
| [Receiver configuration](#receiver-configuration) | `4C03` / `4C04` | Read policy in diagnostics or replace the complete configuration |
| [Signal level](../fm/channel-detection.md#sensitivity-presets) | `4C08` / `4C09` | Production SET and diagnostic GET are separate from detection thresholds |
| [Channel thresholds](../fm/channel-detection.md#qualcomm-channel-thresholds) | `4C18` / `4C17` | Read before updating SINR. Preserve sample count and detector bounds. |
| [Mute](../fm/soft-mute.md) / [stereo](../fm/stereo-blend.md) | `4C05` / `4C06` | Status alone acknowledges a request |
| Station parameters | `4C0A` | Periodic asynchronous completion carries metrics |
| Tune | `5401` | LE kHz. A successful status still needs event `01` |
| Search / cancel | `4C0E` / `4C11` | Search complete `12` and tune events have distinct responsibilities |
| Slimbus | `FC0E` | Audio path setup, separate from RF lock |
| Diagnostic reads | `FC07` / `4C1C` | Station debug and blend table, isolated builds only |

The [three reception modes](../fm/stereo-blend.md#configuration-by-purpose) differ only in the first two payload bytes. Enable applies the request after receiver configuration. Live changes send only `0x4C06`. Tuning, seek, scanning, region and spacing changes require no additional stereo command on the tested stack.

For example, `06 4C 04 00 01 00 00` requests automatic stereo. `0F 04 01 06 4C 00` acknowledges it. There are no returned mode bytes in this example. The [event parser](../../fmbin-rs/src/backend/hci_qcom/events.rs) also handles nonzero status on asynchronous commands. Clear the appropriate pending flag, roll a rejected tune back to the last confirmed frequency and wake waiters. Never treat an unrelated credit or a stale station event as the pending response.

## Receiver configuration

[Helium](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L222-L232) defines `GET_RECV_CONF` (`0x4C03`, no parameters) and `SET_RECV_CONF` (`0x4C04`). The [successful read](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L650-L653) returns status followed by the same 12 data bytes as the [write structure](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L334-L341). Byte positions below are zero-based, excluding status. RFM builds writes from its own state. The [initial state](../../fmbin-rs/src/backend/hci_qcom/state.rs) uses the European profile before startup preferences are applied. The read was used in the diagnostic build.

| Byte | Field | [RFM encoding](../../fmbin-rs/src/backend/hci_qcom/protocol.rs) | EU example at 100 kHz |
|---:|---|---|---|
|0|`emphasis`|[Regional de-emphasis](../../fmbin-rs/src/radio/region.rs)|`01` (50 µs)|
|1|`ch_spacing`|0 = 200, 1 = 100, 2 = 50 kHz|`01`|
|2|`rds_std`|Regional data standard|`01` (RDS)|
|3|`hlsi`|[Injection policy](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L778-L782) 0 automatic, 1 low side, 2 high side|`00`|
|4–7|`band_low_limit`|Little-endian i32 kHz|`CC 55 01 00` (87500)|
|8–11|`band_high_limit`|Little-endian i32 kHz|`E0 A5 01 00` (108000)|

[apply_recv_conf](../../fmbin-rs/src/backend/hci_qcom/tuner.rs) always sets `hlsi = 0`. [set_region and set_spacing](../../fmbin-rs/src/backend/hci_qcom/mod.rs) rebuild and transmit the entire configuration when enabled. The region profile supplies the band, emphasis and RDS standard. The spacing code comes from the current step size. Either operation can therefore replace a diagnostic forced policy, even when reapplying the same region.

When testing [injection side](../fm/frequency-conversion.md#intermediate-frequency-and-injection-side), verify the complete configuration and preserve every unrelated byte. On vayu the controller accepted the three tested policies and returned the requested values after ordinary tuning. A read of zero confirms the automatic policy. It leaves the actual oscillator choice hidden. The [measured response](../research/qualcomm-channel-detector.md#injection-side-comparison) depends on frequency and cannot reliably reveal that choice.

## Search requests

`0x4C0E` carries `srch_mode, scan_time, srch_dir` in wire order. Current requests use `00 00 00` for upward seek, `00 00 01` for downward seek and `01 00 00` for upward full-band scan. [Rust](../../fmbin-rs/src/backend/hci_qcom/events.rs) uses pending operation and frequency state to collect ascending scan candidates and stop on wrap or capacity. Keep `TUNE_STATUS` distinct from search completion. A subevent alone does not determine the originating operation. See the [event and scan comparisons](../research/qualcomm-search-behavior.md#native-search).

The [Helium command family](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L236-L239) and [HAL dispatch](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L1126-L1164) distinguish `SEARCH_STATIONS` (0x4C0E) from `SEARCH_RDS_STATIONS` (0x4C0F, PTY or PI) and `SEARCH_STATIONS_LIST` (0x4C10, strong or weak list mode). RFM uses the first for both `seekhw` and `searchhw`. Zero dwell still permits acquisition time. `CANCEL_SEARCH` (0x4C11) has an empty payload.

1. Command Status acknowledges acceptance. A seek destination needs tune status and a separate asynchronous end. A scan hard-mutes and tunes the upper edge first so an upward search can include the lower edge.
2. A candidate is a tune notification during active scan. RFM uses operation state and frequency. It ignores raw progress 05 for collection. A non-increasing frequency, including a repeat after a previous hit, triggers cancellation. Otherwise only in-band values enter the [unique result buffer](../../fmbin-rs/src/radio/scan.rs), capped at 64. Each addition emits progress. Reaching capacity triggers cancellation.
3. On active scan completion, the helper publishes a sorted list. Java can replace the active favorites from this array. A listed frequency is an independent assignment used for validation. Neither candidate status nor inclusion in the helper result proves an active service.

Read [search lifecycle](../research/qualcomm-search-lifecycle.md) before changing cancellation, timeouts or result publication. A late tune or end can cross operations. A second [same-frequency notification](../research/qualcomm-channel-detector.md#same-frequency-metadata-reset) can also reset RDS without changing the displayed frequency.

## Lifecycle checks for changes

1. [Enable](../../fmbin-rs/src/backend/hci_qcom/mod.rs) applies the region profile and attempts Slimbus before enabling the receiver. It then applies receiver config, stereo request, antenna, soft mute, thresholds, applicable notch setting, RDS and tuning. Some hardware fixes antenna selection. A rejected antenna or optional notch request during setup can be nonfatal.
2. Synchronous commands serialize with `cmd_tx_lock` and wait for a matching completion or negative status. [Timeouts](../../fmbin-rs/src/backend/hci_qcom/state.rs) are 3 s for enable, normally 2 s per synchronous command, 5 s stale metric and 15 s stale seek. Metric requests also recover a stalled tune after 2 s. A scan first waits for the exact upper-edge tune before starting wraparound search. Ordinary seek needs tune status and search completion in either order. Preserve those distinctions when coalescing rapid jumps.
3. [RDS handling](../../fmbin-rs/src/backend/hci_qcom/rds.rs) combines processed PS, RT, AF, ECC and RT+ with raw groups for clock and programme type name. A raw group is eight data bytes plus four status bytes. Require `(status & 0xF8) == 0x78` for all four blocks before decoding 4A clock or 10A programme type name. The normal processed mask is `EF` with AF jump in bit 4 if requested. Reset stale station information at transitions.
4. Shut down using the helper protocol. Allow up to 2 s for disable, then up to 500 ms for the close callback. [main.rs](../../fmbin-rs/src/main.rs) terminates via the immediate exit path to avoid a vendor destructor crash with a joinable thread. Do not remove that path merely because host tests exit normally.

The transport view cannot locate a specific adaptive algorithm inside controller firmware or a DSP. The [no-polling result](../research/qualcomm-stereo-behavior.md#periodic-stereo-narrowing) narrows the possible causes without identifying that internal owner.
