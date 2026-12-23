# How to choose the right backend

[Engineering index](../README.md) · [Architecture](../architecture.md) · [Native reference](../../fmbin-rs/ARCHITECTURE.md)

Start with [factory.rs](../../fmbin-rs/src/backend/factory.rs), a probe and the actual helper ready event. The installed library, driver name and selected ABI matter more than a phone brand.

| Probe evidence | Kind | Key distinction |
|---|---|---|
| `/dev/radio0` plus RTC6226 driver symlink or name | [v4l2_rtc6226](v4l2_qcom.md) | Richwave variant in the shared V4L2 module |
| Node plus Iris or Tavarua name | [v4l2_qcom](v4l2_qcom.md) | Qualcomm V4L2 control IDs and events |
| Node plus S610 name | [v4l2_exynos](v4l2_exynos.md) | Samsung-specific frequency scaling, mute and blend |
| No matching usable V4L2 classification, FM HCI library found | [hci_qcom](hci_qcom.md) | Vendor command library and asynchronous events |
| No matching path | `none` | No automatic hardware backend |

When the sysfs name is absent and the node exists, the legacy fallback is Qualcomm V4L2. An RTC6226 driver link takes precedence because some Sony builds restrict name reads. An explicitly unrecognized name instead allows the library fallback. A matched file is insufficient proof of loading, service availability, power-up or audio routing.

See [tested phones](../../README.md#tested-devices). A future backend should document its detector, frequency units, power sequence, live status source, supported controls, negotiated capture route and device evidence before joining this table.
