use std::cell::Cell;

use fmbin::backend::v4l2_base::{freq_to_khz, khz_to_freq};
use fmbin::protocol::frame::parse_control_request_line;
use fmbin::protocol::json::{
    build_native_event_json, build_radio_state_patch_json, build_ready_json, build_response_json,
    build_search_done_json, build_search_progress_json, build_spectrum_done_json,
    build_spectrum_point_json,
};
use fmbin::protocol::state::{MetricPatch, RadioStateCache, RadioStatePatch, Response};
use fmbin::radio::config::{StartupConfig, StartupRegion, StereoMode, parse_startup_config};
use fmbin::radio::deadline::PeriodicDeadline;
use fmbin::radio::region::{clamp_frequency_to_region, get_region_profile};
use fmbin::radio::rmssi::{decode_rmssi, format_frequency_list_khz, format_hex_dump};
use fmbin::radio::scan::{MAX_SCAN_STATIONS, ScanAddResult, ScanResultCollector};
use fmbin::radio::spectrum::{SPECTRUM_STEP_KHZ, median_i32, spectrum_frequencies};
use fmbin::rds::ebu_latin::convert_ebu_latin_to_utf8;
use serde_json::Value;

#[test]
fn parses_valid_startup_config_in_any_order() {
    let args = [
        "enable",
        "af=1",
        "antenna=2",
        "soft_mute=0",
        "stereo=auto",
        "spacing=100",
        "region=jp",
        "freq=82500",
    ];
    let cfg = parse_startup_config(&args).unwrap();
    assert_eq!(
        cfg,
        StartupConfig {
            frequency_khz: 82_500,
            region: StartupRegion::Japan,
            spacing_khz: 100,
            stereo: StereoMode::Auto,
            soft_mute: false,
            antenna: 2,
            auto_af: true,
        }
    );
}

#[test]
fn rejects_invalid_startup_configs() {
    assert_eq!(
        parse_startup_config(&["enable", "freq=87500"]),
        Err("enable requires seven named parameters")
    );
    assert_eq!(
        parse_startup_config(&[
            "enable",
            "freq=82500",
            "region=eu",
            "spacing=100",
            "stereo=auto",
            "soft_mute=1",
            "antenna=0",
            "af=0",
        ]),
        Err("freq outside region")
    );
    assert_eq!(
        parse_startup_config(&[
            "enable",
            "freq=87500",
            "freq=88000",
            "spacing=100",
            "stereo=auto",
            "soft_mute=1",
            "antenna=0",
            "af=0",
        ]),
        Err("duplicate freq")
    );
    assert_eq!(
        parse_startup_config(&[
            "enable",
            "freq=+87500",
            "region=eu",
            "spacing=100",
            "stereo=auto",
            "soft_mute=1",
            "antenna=0",
            "af=0",
        ]),
        Err("invalid freq")
    );
    assert_eq!(
        parse_startup_config(&[
            "enable",
            "freq=87500",
            "region=eu",
            "spacing=75",
            "stereo=auto",
            "soft_mute=1",
            "antenna=0",
            "af=0",
        ]),
        Err("invalid spacing")
    );
    for arg in [
        "stereo=0",
        "stereo=1",
        "stereo=2",
        "stereo=false",
        "stereo=true",
    ] {
        assert_eq!(
            parse_startup_config(&[
                "enable",
                "freq=87500",
                "region=eu",
                "spacing=100",
                arg,
                "soft_mute=1",
                "antenna=0",
                "af=0",
            ]),
            Err("invalid stereo")
        );
    }
    assert_eq!(
        parse_startup_config(&[
            "enable",
            "freq=87500",
            "region=eu",
            "spacing=100",
            "stereo=auto",
            "soft_mute=1",
            "antenna=256",
            "af=0",
        ]),
        Err("invalid antenna")
    );
}

#[test]
fn spectrum_grid_and_median_helpers() {
    let freqs = spectrum_frequencies(87_500, 108_000, SPECTRUM_STEP_KHZ);
    assert_eq!(freqs.len(), 411);
    assert_eq!(freqs.first().copied(), Some(87_500));
    assert_eq!(freqs.last().copied(), Some(108_000));
    assert!(spectrum_frequencies(108_000, 87_500, 50).is_empty());
    assert!(spectrum_frequencies(87_500, 108_000, 0).is_empty());

    assert_eq!(median_i32(&mut []), None);
    assert_eq!(median_i32(&mut [-70]), Some(-70));
    assert_eq!(median_i32(&mut [-50, -90, -70]), Some(-70));
    assert_eq!(median_i32(&mut [-80, -60]), Some(-70));
}

#[test]
fn region_profiles_and_clamping() {
    let eu = get_region_profile(StartupRegion::Europe);
    assert_eq!(
        (eu.lower_frequency_khz, eu.upper_frequency_khz),
        (87_500, 108_000)
    );
    assert_eq!(
        (
            eu.emphasis,
            eu.rds_standard,
            eu.legacy_band,
            eu.helium_region
        ),
        (1, 1, 1, 1)
    );

    let us = get_region_profile(StartupRegion::UnitedStates);
    assert_eq!(
        (
            us.emphasis,
            us.rds_standard,
            us.legacy_band,
            us.helium_region
        ),
        (0, 0, 1, 0)
    );

    let jp = get_region_profile(StartupRegion::Japan);
    assert_eq!(
        (jp.lower_frequency_khz, jp.upper_frequency_khz),
        (76_000, 95_000)
    );
    assert_eq!((jp.legacy_band, jp.helium_region), (2, 2));
    assert_eq!(clamp_frequency_to_region(jp, 70_000), 76_000);
    assert_eq!(clamp_frequency_to_region(jp, 88_000), 88_000);
    assert_eq!(clamp_frequency_to_region(jp, 108_000), 95_000);

    let jpw = get_region_profile(StartupRegion::JapanWide);
    assert_eq!(
        (jpw.lower_frequency_khz, jpw.upper_frequency_khz),
        (76_000, 108_000)
    );
    assert_eq!((jpw.legacy_band, jpw.helium_region), (3, 3));
}

#[test]
fn scan_result_collector_deduplicates_sorts_and_caps() {
    let mut collector = ScanResultCollector::new();
    assert_eq!(collector.add(0), ScanAddResult::Invalid);
    assert_eq!(collector.add(-10), ScanAddResult::Invalid);
    assert_eq!(collector.add(101_100), ScanAddResult::Added);
    assert_eq!(collector.add(88_500), ScanAddResult::Added);
    assert_eq!(collector.add(101_100), ScanAddResult::Duplicate);
    assert_eq!(collector.sorted(), vec![88_500, 101_100]);

    for i in 0..(MAX_SCAN_STATIONS - 2) {
        assert_eq!(
            collector.add(90_000 + (i as i32) * 100),
            ScanAddResult::Added
        );
    }

    assert_eq!(collector.count(), MAX_SCAN_STATIONS);
    assert_eq!(collector.add(107_900), ScanAddResult::Full);

    collector.reset();
    assert_eq!(collector.count(), 0);
    assert!(collector.sorted().is_empty());
}

#[test]
fn rmssi_formatting_and_v4l2_units() {
    assert_eq!(decode_rmssi(0), 0);
    assert_eq!(decode_rmssi(127), 127);
    assert_eq!(decode_rmssi(128), -128);
    assert_eq!(decode_rmssi(156), -100);
    assert_eq!(decode_rmssi(255), -1);
    assert_eq!(decode_rmssi(0x100 + 156), -100);
    assert_eq!(decode_rmssi(-75), -75);

    assert_eq!(format_frequency_list_khz::<u32>(&[]), "");
    assert_eq!(format_frequency_list_khz(&[87_500u32]), "87500");
    assert_eq!(
        format_frequency_list_khz(&[87_500i32, 100_100, 108_000]),
        "87500 100100 108000"
    );

    assert_eq!(format_hex_dump(&[], 16), "");
    assert_eq!(format_hex_dump(&[0x01, 0xab, 0xff], 16), "01 ab ff");
    assert_eq!(format_hex_dump(&[0x01, 0xab, 0xff], 2), "01 ab");

    assert_eq!(khz_to_freq(87_500), 1_400_000);
    assert_eq!(freq_to_khz(1_400_000), 87_500);
    assert_eq!(khz_to_freq(108_000), 1_728_000);
    assert_eq!(freq_to_khz(1_728_000), 108_000);
}

#[test]
fn periodic_deadline_restarts_without_catchup() {
    let now = Cell::new(1000u64);
    let mut deadline = PeriodicDeadline::new(2000, || now.get());
    assert_eq!(deadline.remaining_ms(), 2000);
    assert!(!deadline.is_due());

    now.set(2500);
    assert_eq!(deadline.remaining_ms(), 500);
    assert!(!deadline.is_due());

    now.set(3000);
    assert_eq!(deadline.remaining_ms(), 0);
    assert!(deadline.is_due());

    now.set(9500);
    deadline.restart();
    assert_eq!(deadline.remaining_ms(), 2000);
    assert!(!deadline.is_due());
}

#[test]
fn ebu_latin_conversion_respects_utf8_boundaries() {
    assert_eq!(convert_ebu_latin_to_utf8(&[0xA9, 0x82, 0x24], 64), "€é¤");
    assert_eq!(convert_ebu_latin_to_utf8(&[0xA9, 0x82], 4), "€");
    assert_eq!(convert_ebu_latin_to_utf8(&[0xA9, 0x82], 5), "€é");
}

#[test]
fn control_request_frame_parsing() {
    let req = parse_control_request_line("1\tinit").unwrap();
    assert_eq!(req.id, 1);
    assert_eq!(req.command, "init");

    let req = parse_control_request_line("42\tsetfreq 101100").unwrap();
    assert_eq!(req.id, 42);
    assert_eq!(req.command, "setfreq 101100");

    for bad in [
        "",
        "init",
        "\tinit",
        "1\t",
        "0\tinit",
        "-1\tinit",
        "+1\tinit",
        "abc\tinit",
        "1\tinit\r",
        "1\tinit\n",
        "1\tin\0it",
    ] {
        assert!(
            parse_control_request_line(bad).is_none(),
            "expected None for {bad:?}"
        );
    }
}

#[test]
fn json_envelopes_state_dedup_and_rt_plus() {
    assert_eq!(
        build_native_event_json("seek_done").as_deref(),
        Some(r#"{"type":"seek_done"}"#)
    );
    assert!(build_native_event_json("").is_none());
    assert_eq!(
        build_ready_json(1234, Some("hci_qcom")),
        r#"{"type":"ready","pid":1234,"backend":"hci_qcom"}"#
    );
    assert_eq!(
        build_ready_json(1234, None),
        r#"{"type":"ready","pid":1234}"#
    );
    assert_eq!(
        build_response_json(7, &Response::ok("ok")),
        r#"{"type":"response","id":7,"ok":true,"data":"ok"}"#
    );
    assert_eq!(
        build_response_json(8, &Response::err("ERR_IVD_CFG")),
        r#"{"type":"response","id":8,"ok":false,"data":"ERR_IVD_CFG"}"#
    );
    assert_eq!(
        build_search_progress_json(3),
        r#"{"type":"search_progress","count":3}"#
    );
    assert_eq!(
        build_search_done_json(&[88_500, 101_100]),
        r#"{"type":"search_done","stations":[88500,101100]}"#
    );
    assert_eq!(
        build_spectrum_point_json(87_500, Some(-62), Some(21)),
        r#"{"type":"spectrum_point","frequency":87500,"rmssi":-62,"sinr":21}"#
    );
    assert_eq!(
        build_spectrum_point_json(87_550, Some(-95), None),
        r#"{"type":"spectrum_point","frequency":87550,"rmssi":-95}"#
    );
    assert_eq!(
        build_spectrum_done_json(false),
        r#"{"type":"spectrum_done","cancelled":false}"#
    );
    assert_eq!(
        build_spectrum_done_json(true),
        r#"{"type":"spectrum_done","cancelled":true}"#
    );

    let mut cache = RadioStateCache::default();

    let mut clear_absent = RadioStatePatch::empty();
    clear_absent.rmssi = MetricPatch::Clear;
    assert!(build_radio_state_patch_json(&cache, &clear_absent).is_none());

    let mut first = RadioStatePatch::empty();
    first.frequency_khz = Some(101_100);
    first.rmssi = MetricPatch::Value(-70);
    assert_eq!(
        build_radio_state_patch_json(&cache, &first).as_deref(),
        Some(r#"{"type":"state","frequency":101100,"rmssi":-70}"#)
    );
    cache.apply(&first);
    assert!(build_radio_state_patch_json(&cache, &first).is_none());

    let mut switch = RadioStatePatch::empty();
    switch.rmssi = MetricPatch::Clear;
    switch.sinr = MetricPatch::Value(15);
    assert_eq!(
        build_radio_state_patch_json(&cache, &switch).as_deref(),
        Some(r#"{"type":"state","rmssi":null,"sinr":15}"#)
    );
    cache.apply(&switch);

    let mut retune = RadioStatePatch::empty();
    retune.frequency_khz = Some(102_500);
    cache.apply(&retune);
    assert_eq!(cache.sinr, None);
    assert_eq!(cache.rmssi, None);

    let mut patch = RadioStatePatch::empty();
    patch.ps = Some("BBC R1".into());
    patch.ptyn = Some("ROCK".into());
    patch.ct = Some("2026-12-13 00:07:00".into());
    patch.tp = Some(true);
    patch.ta = Some(true);
    patch.ms = Some("music".into());
    patch.rt_plus.insert(1, "Song".into());
    patch.rt_plus.insert(4, "Artist".into());
    patch.rt_plus.insert(54, "Reserved".into());
    let json = build_radio_state_patch_json(&cache, &patch).unwrap();
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["rds"]["ps"], "BBC R1");
    assert_eq!(v["rds"]["ptyn"], "ROCK");
    assert_eq!(v["rds"]["ct"], "2026-12-13 00:07:00");
    assert_eq!(v["rds"]["tp"], true);
    assert_eq!(v["rds"]["ta"], true);
    assert_eq!(v["rds"]["ms"], "music");
    assert_eq!(v["rds"]["rt_plus"]["ITEM.TITLE"], "Song");
    assert_eq!(v["rds"]["rt_plus"]["ITEM.ARTIST"], "Artist");
    assert!(v["rds"]["rt_plus"].get("RESERVED").is_none());
    cache.apply(&patch);

    let reset = RadioStatePatch::station_metadata_reset();
    let json = build_radio_state_patch_json(&cache, &reset).unwrap();
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["rds"]["ps"], "");
    assert_eq!(v["rds"]["ptyn"], "");
    assert_eq!(v["rds"]["ct"], "");
    assert_eq!(v["rds"]["tp"], false);
    assert_eq!(v["rds"]["ta"], false);
    assert_eq!(v["rds"]["ms"], "");
    assert_eq!(v["rds"]["pty"], 0);
    assert_eq!(v["rds"]["af"], serde_json::json!([]));
    assert_eq!(v["rds"]["rt_plus"]["ITEM.TITLE"], "");
    assert_eq!(v["rds"]["rt_plus"]["ITEM.ARTIST"], "");
}

#[test]
fn periodic_deadline_shortening_triggers_immediately_and_lengthening_restarts() {
    let now = Cell::new(1000_u64);
    let mut deadline = PeriodicDeadline::new(2000, || now.get());
    assert_eq!(deadline.interval_ms(), 2000);
    assert_eq!(deadline.remaining_ms(), 2000);
    assert!(!deadline.is_due());

    now.set(1200);
    deadline.set_interval_ms(350);
    assert_eq!(deadline.interval_ms(), 350);
    assert!(deadline.is_due());

    deadline.restart();
    assert_eq!(deadline.remaining_ms(), 350);

    deadline.set_interval_ms(2000);
    assert_eq!(deadline.interval_ms(), 2000);
    assert!(!deadline.is_due());
    assert_eq!(deadline.remaining_ms(), 2000);
}

#[test]
fn startup_accepts_named_stereo_modes() {
    assert_eq!(StartupConfig::default().stereo, StereoMode::Auto);
    for (flag, mode) in [
        ("auto", StereoMode::Auto),
        ("mono", StereoMode::Mono),
        ("prefer_stereo", StereoMode::PreferStereo),
    ] {
        let arg = format!("stereo={flag}");
        let cfg = parse_startup_config(&[
            "enable",
            "freq=98500",
            "region=eu",
            "spacing=100",
            &arg,
            "soft_mute=1",
            "antenna=0",
            "af=0",
        ])
        .unwrap();
        assert_eq!(cfg.stereo, mode);
    }
}
