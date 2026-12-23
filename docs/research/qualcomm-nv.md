# Qualcomm firmware, configuration and the extra byte

[Engineering index](../README.md) · [Receiver path](../backends/hci_qcom.md) · [Reproduction](methodology.md) · [Firmware evidence CSV](firmware.csv)

A firmware patch can supply controller code loaded during startup. An **NV** file supplies nonvolatile structured configuration. Downloading these into the chip can initialize volatile state. A runtime command can change that state again. Matching a runtime reply to an NV value can identify a likely default, but cannot tell us whether the receiver loaded it once, recalculated it or reloaded an identical value later.

## FM records at a glance

| Tag (decimal) | Observed payload | Evidence and confidence | Related HCI read |
|---|---:|---|---|
| 44 | 58 bytes | High confidence in the blend table match. All bytes match the live response in the selected comparison. The final byte's role is unknown. | `GET_BLEND_TABLE` (`0x4C1C`) |
| 46 | 59 bytes where present | Two variants. Only the form with first coefficient 0x20 fits the proposed gain curve. The consumer is unknown. | None identified |
| 76 | 128 bytes where present | Some words resemble frequencies. Units and spur-related interpretation remain unverified. | None identified |

## How we identified the active input

The Poco X3 Pro (vayu) ran LineageOS 24.0-20261220-NIGHTLY, Android 17 API 37 with an Android 13 vendor build V14.0.3.0.TJUMIXM. The `hci_qcom` helper loaded `/system_ext/lib64/libfm-hci.so`. See the [transport evidence](../backends/hci_qcom.md).

An inotify watch on `/vendor/bt_firmware/image` during a fresh HCI helper start recorded open → access → close for `crbtfw21.tlv` and then `crnv21.bin`. No board-suffixed file appeared. Directory reads were kept outside the observation interval. This identifies the leading candidates for that start. Inotify did not identify a reader PID or expose the download bytes. In particular, the presence of `crnv21.b44`, `.b46`, `.b47`, `.b55` and `.b71` in the directory cannot identify which was selected.

The first GET after transport initialization yielded status `0C`. Discard its payload for interpretation. The first successful GET immediately after receiver enable, **before** region configuration, stereo setup or tuning, agreed with all later successful reads. Eleven successful reads had identical bytes. The table remained the same after changing stereo modes. We observed no differing host override. An internal change before the earliest successful GET or a reload of identical bytes would be invisible.

## Controller code and delegation

In the Xiaomi packages examined, `BTFM.bin` is a filesystem image containing multiple controller inputs. A filename on that image establishes availability. A file access narrows the candidates. Establishing which bytes were transferred requires loader evidence, and establishing which branch actually ran requires execution evidence. Even a matching live configuration cannot prove that chain.

**Reference artifact.** The Poco file `/vendor/bt_firmware/image/crbtfw21.tlv` has SHA-256 `46a09f53f93c4e6e0d03cac8e69b3653216b2f1df86de0dbed62fc003e61a6f7`. Its embedded marker is `BTFM.CHE.2.1.5-00254-QCACHROMZ-1` near a July 14, 2020 date. The [Linux packed header](https://github.com/torvalds/linux/blob/038d61fd642278bab63ee8ef722c50d10ab01e8f/drivers/bluetooth/btqca.h#L120-L145) gives product `000A`, ROM build `0201` and patch version `0002` in hex. These describe the patch and intended ROM family. They are insufficient to identify a live software revision. The [Linux loader](https://github.com/torvalds/linux/blob/038d61fd642278bab63ee8ef722c50d10ab01e8f/drivers/bluetooth/btqca.c#L814-L911) uses CR filenames on several WCN399x parts.

**Reproduction.** For this 229812-byte type-1 file, start the 229528-byte data region at file offset `0x1C`. The remaining 256 bytes and these boundaries are image-specific. All offsets below are relative to the data region. Disassemble as little-endian Arm Thumb with 32-bit pointers. The header entry `0x209E4` works as a logical base. Subtracting it from the build-string pointer yields the marker at `0x378E8`. Clear the low Thumb bit of callback pointers before subtracting. For example, `0x55729` resolves to `0x34D44`. Follow the direct calls at `0x222–0x26A` to find 32 pointer stores. Capstone and LLVM agreed on the mnemonics of 162 instructions across six selected blocks. Coherent branches and data references support the instruction set. The exact core remains unknown.

| Static observation on Cherokee | What it establishes |
|---|---|
| Command filter at `0x34D44` | Assembles a little-endian opcode from bytes 0–1 and compares it with Slimbus control `0xFC0E`. Only the match uses byte 3 to distinguish off and on. The other path at `0x34DBE` passes the original pointer through a stub to code outside the image. If `SET_STEREO_MODE` or `GET_BLEND_TABLE` enters this filter, neither is interpreted locally. |
| Descriptor callback at `0x34C1C` | Returns lengths 34 and 249 and separate pointers for decimal IDs 22 and 77 respectively. Other IDs, including 44 and 46, take an external path. Matching sizes in APNV11 suggest FM records, but the runtime namespace is unverified. CRNV21 lacks tag 77 despite the identical local AP11 and CR21 patches. |
| Search code at `0x3553E` | A selector branches for 0 and 1. An unexpected value can reach a diagnostic whose address calculation at `0x355A8` points to `CFG_FM_SRCH_CONFIG_SRCHALGOTYPE` in the error string at `0x35770`. This is executable FM search logic, independent of the stereo question. |

The two external paths recur in `crbtfw21.tlv` and three builds of `apbtfw11.tlv` at the [corresponding NV revisions](#blendtype-across-revisions). Downloadable code can override specific operations while relying on resident code elsewhere. The complete runtime dispatcher is unavailable. Neither ROM placement of stereo processing nor a dedicated decoder can be established from the missing branches.

### Alternative frequency lists

**Strong inference.** The callback at `0x34FB0` processes two codes, bounds converted values to 87600–107900 kHz and tracks up to 25 distinct entries. Codes 225–249 give lengths 1–25 after subtracting 224. Code 224 clears the list and 250 has a separate branch. This combination matches [NRSC-4-B §6.2.1.6.1, tables 10–12](https://www.nrscstandards.org/standards-and-guidelines/documents/archive/nrsc-4-b-standard-2005.pdf#page=15). Radio Data System (RDS) Alternative Frequencies (AF) advertise other carriers for a service. Codes 1–204 cover 87.6–107.9 MHz in 100 kHz steps and 250 marks a following LF/MF frequency. Recognizing the list does not establish how the receiver validates a candidate, confirms the programme or decides to retune.

## Reproduce the offline comparison

Download the firmware ZIPs from the links below. The [lime ROM](https://xmfirmwareupdater.com/miui/lime/stable/V14.0.3.0.SJQEUXM/) is MIUI V14.0.3.0.SJQEUXM for the Redmi 9T. The vayu comparison package is a different regional build from the live phone. Keep a separate extraction directory per archive.

```sh
unzip -p "$archive" firmware-update/BTFM.bin > BTFM.bin
sha256sum BTFM.bin
mkdir -p nv
mcopy -i BTFM.bin '::/image/*nv*.bin' nv/
mtype -i BTFM.bin ::/image/crbtfw21.tlv | strings | grep 'BTFM.CHE'
```

Read the marker **inside that particular patch**. Other chip variants have their own strings in the same FAT image. For Linux, read `qca/crbtfw21.tlv` and `qca/crnv21.bin` directly at the cited revision. No flashing or device access is required. The [extracted evidence](firmware.csv) includes image and file SHA-256, FM body hashes, byte offsets and selected fields. `active-vayu` denotes the collected phone files. Its comparison marker and image hash are deliberately blank. An empty tag offset means absent. `matchesGET` compares every byte with the Poco response.

| Independently inspected source | CHE marker in crbtfw21.tlv | CRNV21 type | Tag 46 bytes |
|---|---|---:|---:|
| [whyred](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_whyred/releases/tag/weekly-29.11.2019), [lavender](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_lavender/releases/tag/weekly-29.01.2021) | 2.1.1.c2 | 2 | absent |
| [Linux WCN3990](https://github.com/wkennington/linux-firmware/commit/f859d9fda9379205c9bcf2eab11fae68891085ee) | 2.1.3.c7 | 2 | absent |
| [ginkgo](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_ginkgo/releases/tag/stable-08.12.2022) | 2.1.4 | 2 | absent |
| [davinci](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_davinci/releases/tag/weekly-31.12.2020), [vayu](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_vayu/releases/tag/stable-05.06.2023), [lime](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_lime/releases/tag/stable-22.05.2023), [sweet](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_sweet/releases/tag/stable-01.12.2026), [surya](https://github.com/XiaomiFirmwareUpdaterReleases/firmware_xiaomi_surya/releases/tag/stable-21.08.2023) | 2.1.5 | 0 | 59 |

The lime `BTFM.bin` SHA-256 is `70eb97448389ad104529b3815e14be15f976be478e10a11d8e1690fd0e6dba5b`. Its `crnv21.bin` and the live vayu counterpart share the entire 1071-byte type-3 body at file offset `0xE37`, SHA-256 `7ea75ef26dfbb25d755d3f260f45eee1a60f9371b0965ddea4c9f22cb18f74ea`. This does **not** establish which file a Redmi 9T used. Multiple packages also share identical records. Package count overstates independent design evidence.

On the phone the five board variants listed above were mutually identical (4814 bytes each). Their type-3 bodies at `0xE9F` match all 1071 bytes of the base file's FM body at `0xE37`. The base file is 4710 bytes, SHA-256 `148255b19bce3b7a048da461279dff908f97365140bd93c18cec32691cf0057c`. The same FM body in the Redmi candidate therefore cannot distinguish even these Poco inputs, much less establish active Redmi state.

### Section and record boundaries

In these files the first byte is type 4 followed by a 24-bit little-endian length excluding the four-byte header. Verify that it spans the file. Walk nested sections with the same header format, rejecting any overrun. In a type-3 FM body use the following loop with absolute file offsets and exclusive ends. This is a read-only parser fragment for the observed layout.

```python
from struct import unpack_from

def fm_records(data, start, end):
    if not 0 <= start <= end <= len(data):
        raise ValueError("invalid section")
    while start < end:
        if start + 12 > end:
            raise ValueError("short record header")
        tag, size = unpack_from("<HH", data, start)
        payload = start + 12   # retain the eight additional header bytes
        if payload + size > end:
            raise ValueError("truncated record")
        yield tag, payload, data[start:payload], data[payload:payload + size]
        start = payload + size
```

In lime, tag 44 payloads at `APNV11:0xFB7`, `CRNV21:0xFFF` and `CMNV12:0x788` match the Poco. `APNV10:0x2F3`, `CRNV20:0xD78` and `CMNV11:0x74F` differ only in byte zero (2). The active vayu record header at `0xFF3` is `2C 00 3A 00` followed by eight zeros. The record itself explicitly declares 58 bytes. For a useful spot check, tag 46 follows at header offset 0x1039, exactly 0xFFF + 58, and its payload begins at 0x1045.

## Tag 44 and GET_BLEND_TABLE

At the Rust HCI callback boundary the complete exchange was as follows. No transport-specific UART prefix is included.

```text
TX  1C 4C 00
RX  0F 3E 01 1C 4C 00
    00 02 00 09 01 19 B5 13 00 01 04 07 0B 10 17 1E
    26 2F 38 43 4F 5C 69 78 87 98 A9 C1 00 00 00 00
    00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
    00 00 00 00 00 00 00 00 00 00
```

RX offset 0 is Command Complete. Offset 1 says 62 bytes follow. Offset 2 gives one command credit, 3–4 echo opcode `0x4C1C` little-endian and 5 is success. Offsets 6–63 are **58 data bytes** in a 64-byte event. The following offsets start at the first data byte.

| Offset | Candidate [Helium field](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L470-L480) | Value |
|---:|---|---:|
|0|BlendType|0|
|1|BlendRampRateUp|2|
|2|BlendDebounceNumSampleUp|0|
|3|BlendDebounceIdxUp|9|
|4|BlendSinrIdxSkipStep|1|
|5|BlendSinrHi|25|
|6|BlendRmssiHi|−75 if signed (B5)|
|7|BlendIndexHi|19|

Data offsets 8–27 increase from 0 to 193. Then 30 zeros follow. The [public constant](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L131) is `0x31` or 49 entries, giving a 57-byte byte-aligned structure. The [GET and SET serializers](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal_cmds.c#L393-L415) and [host copy](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L358-L390) illustrate how this mismatch can disappear inside a HAL. The installed vayu `fm_helium.so` (build ID `0045ed29d237456715d235b5eb5dea73`) also loads `0x39` at `0x9D60` for a write length. It was absent from the helper's maps.

The NV header declares 58 bytes. Subtracting the four bytes for credit, opcode and status from the HCI parameter count independently gives 58. Removing a different number of event-header bytes cannot explain the HAL size. The [Cherokee FMStats change](https://github.com/LineageOS/android_hardware_qcom_fm/commit/8813e0feb3fcdf7f69ff4e8a7e6d9adc52e5d1fd) changed decimal 49 to hexadecimal `0x31`, leaving the count unchanged.

A 50-entry lookup table fits the NV length. So does a 49-entry table with a reserved or extended byte. Preserve the full frame and status. For successful 57- or 58-byte data retain bytes 8–56 and any unknown tail separately. Report other lengths as unknown. Do not silently pad, drop or reinterpret a byte. **SET_BLEND_TABLE (`0x4C1B`) was never tested.** The [historical read-before-modify fix](https://github.com/LineageOS/android_hardware_qcom_fm/commit/db534b0d8d4b27fa6e69cb16b69cc7e8ed70aff7) protects unrelated fields. It cannot establish the accepted SET length on this controller. Keep diagnostics read-only.

## Tag 46

At `0x1045` in the active file the 59 data bytes start with these values and end with 41 zeros.

```text
3F 03 A3 A6 00 01 08 A8 08
20 29 35 45 59 73 95 C1 FA
```

The ninth byte is 8, consistent with the last nonzero index of 50 candidate slots. For i from 0 through 8 the Poco coefficients equal `ceil(250 × 10^((i − 8) × 2.25 / 20))`. This fit does **not** generalize to every tag 46. Two 59-byte forms differ only at payload offset +9, the first candidate coefficient.

| Public WCN3991 CRNV32 example | First coefficient | Span if proportional to amplitude |
|---|---:|---:|
| [CHE 3.2.0-00272](https://gitlab.com/kernel-firmware/linux-firmware/-/blob/1a8b0dc00f77ec8bbc8aece2d1fc19222326efe5/qca/crnv32.bin) | `03` | 38.42 dB |
| [CHE 3.2.0-00442](https://gitlab.com/kernel-firmware/linux-firmware/-/blob/24cc617d85a466ba58a94e3040690d0a43c83226/qca/crnv32.bin) | `20` | 17.86 dB |

Compute `20 × log10(250 / first)` using decimal 3 or 32. Tag 44 stayed fixed while seven bytes of tag 30 and the patch also changed. The [Poco gain change](qualcomm-soft-mute.md#candidate-gain-laws) is compatible with the smaller span. No observed index ties the table to Soft Mute. A special floor, stereo adaptation or interference processing could also produce a monotonic lookup. No documented reader or verified consumer was found.

### BlendType across revisions

Deduplicate by SHA-256 of the **complete type-3 body**, excluding the section header. The [52 earlier rows](firmware.csv) reduce to nine bodies. The 22 public revision/path pairs below give ten, four shared with that set. The six Poco CRNV21 paths add no new body.

| Distinct FM bodies | Type 0 with tag 46 | Type 2 without tag 46 | Neither tag |
|---|---:|---:|---:|
| Earlier corpus | 3 | 4 | 2 |
| Public revisions | 6 | 3 | 1 |
| Union | 8 | 4 | 3 |

The same APNV11 filename changes from type 2 without tag 46 to type 0 with it. This weakens a fixed chip-family explanation. A coordinated release default and an algorithm selector both fit the association. **Type 0 permits active signal blending** on the tested Poco.

For reproduction, read each listed file under `qca/` at each linked linux-firmware revision. The first AP revision includes both files. Later AP entries cover APNV11 only. The final three CR32 revisions include both CRNV32 and CRNV32U.

| Files | Revisions |
|---|---|
| `apnv10.bin, apnv11.bin` | [724c77e5](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/724c77e5b0765d4725e8822288c1bf3b0f5b5502) |
| `apnv11.bin` | [2ee90738](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/2ee90738b79af8a1a347d08f187fda1925c22c52), [8ee52435](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/8ee524354209c2f0f5bb9dab3b2e1a3efe5919b6) |
| `cmnv12.bin, cmnv13.bin` | [42101764](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/421017641e6a6ef389190ac3edf67885183f3de0) |
| `cmnv13.bin, cmnv13s.bin, cmnv13t.bin` | [ca254b03](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/ca254b03dc5b4d80d2601efc3057aae0fc1b2b22) |
| `cmnv13s.bin, cmnv13t.bin` | [6b12b964](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/6b12b9649a91d08163d7f62d52afbf6237953182) |
| `crnv21.bin` | [f859d9fd](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/f859d9fda9379205c9bcf2eab11fae68891085ee) |
| `crnv32.bin` | [54b017d0](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/54b017d06a44bfd9b4c2757cace6cc349afd5bf2), [1a8b0dc0](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/1a8b0dc00f77ec8bbc8aece2d1fc19222326efe5), [24cc617d](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/24cc617d85a466ba58a94e3040690d0a43c83226), [38827028](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/3882702815e4b88bfd2f20b7eb66a3e85cbbb9b9) |
| `crnv32.bin, crnv32u.bin` | [ad1da95d](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/ad1da95d52f1a9206da3ef52f3484f3b89ec6615), [1a08ec92](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/1a08ec9262e943c1e50b1223e3feb5845936b5a6), [0e8f546c](https://gitlab.com/kernel-firmware/linux-firmware/-/commit/0e8f546c4c66a61981fd0341ec0a84563d1cfaaa) |

## Tag 76

Interpreting the 128-byte payload as 32 little-endian unsigned words and omitting `0xFFFFFFFF` yields the following non-padding values, in file order.

| Sample | Values resembling kHz |
|---|---|
|Older CRNV21 (including Linux)|82400, 96000, 104000, 105200|
|Older APNV11|80000, 80400, 82400, 82800, 96000, 104000, 105200, 107600|
|CMNV11 on ginkgo and lime|80000, 82400, 84800, 86000, 96000, 98400, 99600, 102000, 104000, 105200, 107600, 80400, 76800, 82800, 88000, 85400, 101600|

In the sampled CHE 2.1.5 packages CRNV21 and APNV11 contain 128 FF bytes here. The examined CMNV12 files lack tag 76. Frequency units, sentinel meaning and any [spur mitigation](../fm/spur-mitigation.md) role remain hypotheses. No table or calibration writes were used.
