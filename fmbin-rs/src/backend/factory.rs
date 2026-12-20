use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::backend::hci_qcom::HciQcomBackend;
use crate::backend::v4l2_exynos::V4l2ExynosBackend;
use crate::backend::v4l2_qcom::V4l2QcomBackend;
use crate::backend::{Backend, BackendKind};
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::EventSink;

const DRV_LOG: Logger = Logger::new("drv");

const SYSFS_RADIO0_NAME_PATH: &str = "/sys/class/video4linux/radio0/name";
const SYSFS_RADIO0_DRIVER_LINK_PATH: &str = "/sys/class/video4linux/radio0/device/driver";

const FM_HCI_PATHS: &[&str] = &[
    "/system_ext/lib64/libfm-hci.so",
    "/system_ext/lib/libfm-hci.so",
    "/vendor/lib64/libfm-hci.so",
    "/vendor/lib/libfm-hci.so",
    "/system/vendor/lib64/libfm-hci.so",
    "/system/vendor/lib/libfm-hci.so",
    "/odm/lib64/libfm-hci.so",
    "/odm/lib/libfm-hci.so",
    "/system/lib64/libfm-hci.so",
    "/system/lib/libfm-hci.so",
];

pub fn is_qualcomm_v4l2_driver_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }

    let lowered = name.to_ascii_lowercase();
    lowered.contains("iris") || lowered.contains("tavarua")
}

pub fn is_rtc6226_driver_name(name: &str) -> bool {
    !name.is_empty() && name.to_ascii_lowercase().contains("rtc6226")
}

pub fn is_samsung_s610_driver_name(name: &str) -> bool {
    !name.is_empty() && name.to_ascii_lowercase().contains("s610")
}

pub fn classify_backend_kind(
    v4l2_driver_name: Option<&str>,
    has_dev_radio0: bool,
    has_fm_hci_lib: bool,
    has_mediatek_receiver: bool,
) -> BackendKind {
    if let Some(name) = v4l2_driver_name {
        if has_dev_radio0 && is_rtc6226_driver_name(name) {
            return BackendKind::V4l2Rtc6226;
        }

        if has_dev_radio0 && is_qualcomm_v4l2_driver_name(name) {
            return BackendKind::V4l2Qcom;
        }

        if has_dev_radio0 && is_samsung_s610_driver_name(name) {
            return BackendKind::V4l2Exynos;
        }
    }
    if has_mediatek_receiver {
        return BackendKind::MediaTek;
    }
    // Preserve the legacy fallback only when no confirmed receiver was found.
    if v4l2_driver_name.is_none() && has_dev_radio0 {
        return BackendKind::V4l2Qcom;
    }
    if has_fm_hci_lib {
        BackendKind::HciQcom
    } else {
        BackendKind::None
    }
}

fn read_sysfs_radio0_name() -> Option<String> {
    let contents = fs::read_to_string(SYSFS_RADIO0_NAME_PATH).ok()?;
    let line = contents.lines().next().unwrap_or("");
    let trimmed = line.trim_end_matches(['\r', '\n', ' ', '\t']);
    Some(trimmed.to_owned())
}

fn read_sysfs_radio0_driver_link() -> Option<String> {
    let target = fs::read_link(SYSFS_RADIO0_DRIVER_LINK_PATH).ok()?;
    let text = target.to_string_lossy().into_owned();
    if text.is_empty() { None } else { Some(text) }
}

fn has_fm_hci() -> bool {
    FM_HCI_PATHS.iter().any(|p| Path::new(p).exists())
}

fn mediatek_present() -> bool {
    use crate::sys::android::read_system_property as prop;
    use std::os::unix::fs::FileTypeExt;
    if !fs::symlink_metadata("/dev/fm").is_ok_and(|m| m.file_type().is_char_device()) {
        return false;
    }
    let module = fs::read_dir("/sys/module")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|s| s.starts_with("fmradio_drv") || s == "mtk_fm");
    let board = prop("ro.board.platform");
    let hardware = prop("ro.hardware");
    let platform = prop("ro.vendor.fm.platform");
    let chip = prop("persist.vendor.connsys.fm_chipid");
    log_msg!(
        DRV_LOG,
        "mediatek",
        "platform={platform} board={board} hardware={hardware} chip={chip} module={module:?} 50khz={} short_antenna={} arch={} kernel={}",
        prop("persist.vendor.connsys.fm_50khz_support"),
        prop("persist.vendor.connsys.fm_short_antenna_support"),
        std::env::consts::ARCH,
        fs::read_to_string("/proc/sys/kernel/osrelease")
            .unwrap_or_default()
            .trim()
    );
    module.is_some()
        || [&board, &hardware, &platform, &chip].iter().any(|s| {
            s.to_ascii_lowercase()
                .strip_prefix("mt")
                .is_some_and(|n| n.as_bytes().first().is_some_and(u8::is_ascii_digit))
        })
        || chip.starts_with("66")
        || chip.starts_with("0x66")
}

pub fn detect_backend_kind() -> BackendKind {
    static LOGGED: AtomicBool = AtomicBool::new(false);

    let driver_link = read_sysfs_radio0_driver_link();
    let sysfs_name = read_sysfs_radio0_name();
    let has_radio0 = Path::new("/dev/radio0").exists();
    let has_fm_hci_lib = has_fm_hci();

    let known_link = driver_link.as_deref().filter(|link| {
        is_rtc6226_driver_name(link)
            || is_samsung_s610_driver_name(link)
            || is_qualcomm_v4l2_driver_name(link)
    });

    // Sony production builds may deny reads of radio0/name while exposing the
    // bound-driver symlink. Prefer it when it identifies RTC6226.
    let detected_name = known_link.or(sysfs_name.as_deref());

    let kind = classify_backend_kind(
        detected_name,
        has_radio0,
        has_fm_hci_lib,
        mediatek_present(),
    );

    if !LOGGED.swap(true, Ordering::AcqRel) {
        log_msg!(
            DRV_LOG,
            "detect",
            "sysfs={} v4l2_name=\"{}\" driver_link=\"{}\" radio0={} fm_hci={} -> kind={}",
            i32::from(sysfs_name.is_some()),
            sysfs_name.as_deref().unwrap_or("<absent>"),
            driver_link.as_deref().unwrap_or("<absent>"),
            i32::from(has_radio0),
            i32::from(has_fm_hci_lib),
            kind as i32
        );
    }

    kind
}

pub fn create_backend(kind: BackendKind, sink: Arc<dyn EventSink>) -> Option<Box<dyn Backend>> {
    match kind {
        BackendKind::MediaTek => Some(Box::new(super::mediatek::MediaTekBackend::new(sink))),
        BackendKind::V4l2Exynos => Some(Box::new(V4l2ExynosBackend::new(sink))),
        BackendKind::V4l2Qcom => Some(Box::new(V4l2QcomBackend::new(sink))),
        BackendKind::V4l2Rtc6226 => Some(Box::new(V4l2QcomBackend::new_rtc6226(sink))),
        BackendKind::HciQcom => Some(Box::new(HciQcomBackend::new(sink))),
        BackendKind::None => None,
    }
}
