# `hci_qcom` Backend

Direct Qualcomm FM HCI backend (`BackendKind::kHciQcom`, protocol token `hci_qcom`) for Qualcomm Snapdragon devices that ship `libfm-hci.so` (HIDL `vendor.qti.hardware.fm@1.0::IFmHci` or AIDL `vendor.qti.hardware.fm.IFmHci`).

## Layout

- [`hci_qcom_protocol.h`](hci_qcom_protocol.h): frozen `libfm-hci.so` C ABI (`fm_hci_init`, `fm_hci_transmit`, `fm_hci_close`), Qualcomm FM HCI opcodes, event codes, and request/event structs.
- [`hci_qcom_backend.h`](hci_qcom_backend.h) / [`hci_qcom_backend.cpp`](hci_qcom_backend.cpp): `HciQcomBackend` lifecycle, synchronous/asynchronous HCI command dispatch, scan/seek handling, SINR polling, and raw RDS routing.

## RDS Pipeline

The controller runs hardware RDS group processing (`0xEF` in `kHciOpSetRdsGrpProc`, plus optional `AF_JUMP_ENABLE` `0x10`) and delivers CRC-checked processed events directly over `libfm-hci.so`: `HCI_EV_PROGRAM_SERVICE` (`0x09`, including live `TP`/`TA`/`MS` flags), `HCI_EV_RADIO_TEXT` (`0x0A`, incremental RadioText), `HCI_EV_FM_AF_LIST` (`0x0B`), `HCI_EV_EXT_COUNTRY_CODE` (`0x17`), and `HCI_EV_RADIO_TEXT_PLUS_TAG` (`0x19`). In parallel, `kHciOpSetRdsGrpMask` delivers `4A` (Clock Time) and `10A` (PTYN) over `HCI_EV_RDS_RX_DATA` (`0x08`) with per-block `blockStatus` (`(status & 0xF8) == 0x78`) validation, emitting `"ct"` (`YYYY-MM-DD HH:MM:00`) and `"ptyn"` fields in the JSON state stream.
