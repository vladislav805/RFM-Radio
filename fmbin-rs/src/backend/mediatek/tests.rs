use super::*;
use crate::protocol::state::RecordingEventSink;
use device::{Layout, Stereo, Units};
use mediatek_abi::{Arg, Encoding};

#[derive(Default)]
struct Driver {
    powered: bool,
    value_sizes: bool,
    scalar_error: Option<i32>,
    reject_pointer: bool,
    read_started: Option<mpsc::Sender<()>>,
    fail: Option<Op>,
    status: bool,
    bad_echo: bool,
    calls: Vec<Op>,
    stereo: Vec<(bool, i32)>,
    tunes: Vec<[u8; 8]>,
    probes: Vec<u16>,
    reads: usize,
    stale: bool,
}
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Driver>>);
impl Device for Fake {
    fn call(&mut self, enc: Encoding, op: Op, arg: Arg<'_>) -> io::Result<()> {
        let mut d = self.0.lock().unwrap();
        d.calls.push(op);
        if d.value_sizes && enc != Encoding::Value {
            return Err(io::Error::from_raw_os_error(libc::EPERM));
        }
        if d.fail == Some(op) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        match (op, arg) {
            (Op::Chip, Arg::Word(n)) => *n = 0,
            (Op::Powered, Arg::Word(n)) => *n = d.powered.into(),
            (Op::PowerUp | Op::Tune, Arg::Tune(t)) => {
                assert_eq!(op == Op::Tune, d.powered);
                d.powered = true;
                d.tunes.push(t.0);
                if d.bad_echo {
                    t.0[6] = 1;
                }
                if d.status {
                    t.0[0] = 1
                }
            }
            (Op::PowerDown, Arg::Word(n)) => {
                assert_eq!(*n, 0);
                d.powered = false
            }
            (Op::Stereo, Arg::Scalar(n)) => {
                assert!(d.powered);
                d.stereo.push((false, n.into()));
                if let Some(errno) = d.scalar_error {
                    return Err(io::Error::from_raw_os_error(errno));
                }
            }
            (Op::Stereo, Arg::Word(n)) => {
                d.stereo.push((true, *n));
                if d.reject_pointer {
                    return Err(io::Error::from_raw_os_error(libc::EIO));
                }
            }
            (Op::RdsSupport, Arg::Word(n)) => *n = 1,
            (Op::Rssi, Arg::Word(n)) => *n = -68,
            (Op::Rds | Op::Mute, Arg::Word(n)) => assert!([0, 1].contains(n)),
            (Op::Probe, Arg::Probe(p)) => {
                assert_eq!((p.padding, p.valid, p.rssi), (0, 0, 0));
                d.probes.push(p.freq);
                p.valid = i32::from(matches!(p.freq, 8750 | 9840 | 9860 | 10800));
                p.rssi = -190;
            }
            _ => panic!("wrong argument for {op:?}"),
        }
        Ok(())
    }
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        let mut d = self.0.lock().unwrap();
        d.reads += 1;
        if let Some(tx) = d.read_started.take() {
            drop(d);
            tx.send(()).unwrap();
            thread::sleep(Duration::from_millis(100));
            return Err(io::ErrorKind::Interrupted.into());
        }
        if d.stale {
            return Err(io::Error::from_raw_os_error(libc::ENODEV));
        }
        Ok(0)
    }
}
fn config() -> StartupConfig {
    StartupConfig {
        frequency_khz: 98500,
        spacing_khz: 100,
        ..Default::default()
    }
}
fn setup(fake: &Fake) -> (Session, Arc<RecordingEventSink>) {
    let sink = RecordingEventSink::new();
    let radio = Radio::identify(Box::new(fake.clone())).unwrap();
    (Session::new(radio, sink.clone()), sink)
}
#[test]
fn command_sizes_and_rasters() {
    for width in [4, 8] {
        assert_eq!(
            Op::PowerUp.request(Encoding::Pointer, width),
            0xc000f500 | (width << 16)
        );
        assert_eq!(Op::Stereo.request(Encoding::Pointer, width), 0xc004f525);
        assert_eq!(Op::Chip.request(Encoding::Value, width), 0xc002f50a);
        assert_eq!(Op::Probe.request(Encoding::Value, width), 0xc00cf53f);
    }
    let mut c = config();
    assert_eq!(device::startup(c).unwrap().0, [0, 1, 1, 0, 0, 4, 0, 40]);
    c.spacing_khz = 200;
    assert_eq!(device::startup(c).unwrap_err(), "ERR_MTK_PROBE_GRID");
    c.region = StartupRegion::UnitedStates;
    assert_eq!(device::startup(c).unwrap().0, [0, 1, 2, 0, 1, 4, 10, 40]);
    c.region = StartupRegion::Japan;
    assert_eq!(device::startup(c).unwrap().0, [0, 2, 2, 0, 0, 3, 0, 30]);
    assert_eq!(bounds(c.region), (76000, 90000));
    c.spacing_khz = 50;
    c.region = StartupRegion::JapanWide;
    assert_eq!(device::startup(c).unwrap().0, [0, 3, 5, 0, 0, 3, 0, 30]);
}
#[test]
fn negotiate_only_after_powerup_and_never_publish_the_probe() {
    for modern in [false, true] {
        let fake = Fake::default();
        if modern {
            fake.0.lock().unwrap().scalar_error = Some(libc::EFAULT)
        }
        let (mut s, sink) = setup(&fake);
        s.command(Command::Enable(config())).unwrap();
        let abi = s.radio.abi.unwrap();
        let expected = if modern {
            (Layout::Deemphasis, Stereo::Pointer, Units::Khz10)
        } else {
            (Layout::Legacy, Stereo::Scalar, Units::Khz100)
        };
        assert_eq!((abi.layout, abi.stereo, abi.units), expected);
        assert_eq!(sink.lines().len(), 1);
        assert!(sink.lines()[0].contains("98500"));
        assert!(!sink.lines()[0].contains("102400"));
        let d = fake.0.lock().unwrap();
        assert_eq!(d.tunes.len(), 2);
        if modern {
            assert_eq!(d.tunes[1], [0, 1, 1, 0, 0, 0, 122, 38]);
            assert_eq!(d.stereo, [(false, 0), (true, 0), (true, 1)]);
        } else {
            assert_eq!(d.tunes[1], [0, 1, 1, 0, 217, 3, 0, 0]);
            assert_eq!(d.stereo, [(false, 0), (false, 1)]);
        }
        drop(d);
        assert_eq!(s.command(Command::Spacing(50)).is_ok(), modern);
        assert_eq!(s.command(Command::Tune(98550)).is_ok(), modern);
        s.command(Command::Region(StartupRegion::UnitedStates))
            .unwrap();
        s.command(Command::Stop).unwrap();
        let d = fake.0.lock().unwrap();
        assert!(!d.powered);
        assert_eq!(
            d.calls.iter().filter(|&&op| op == Op::PowerUp).count(),
            if modern { 2 } else { 1 }
        );
        assert_eq!(
            d.stereo.iter().filter(|&&(ptr, _)| !ptr).count(),
            if modern { 1 } else { 2 }
        );
    }
}
#[test]
fn failed_negotiation_rolls_back_and_can_retry() {
    for errno in [
        libc::EIO,
        libc::EPERM,
        libc::ENOTTY,
        libc::EINTR,
        libc::EFAULT,
    ] {
        let fake = Fake::default();
        fake.0.lock().unwrap().scalar_error = Some(errno);
        if errno == libc::EFAULT {
            fake.0.lock().unwrap().value_sizes = true;
        }
        let (mut s, sink) = setup(&fake);
        assert!(s.command(Command::Enable(config())).is_err());
        assert!(s.radio.abi.is_none() && sink.lines().is_empty());
        let mut d = fake.0.lock().unwrap();
        assert!(!d.powered);
        assert_eq!(d.stereo.len(), if errno == libc::EFAULT { 2 } else { 1 });
        d.scalar_error = None;
        drop(d);
        s.command(Command::Enable(config())).unwrap();
    }
}
#[test]
fn reject_busy_and_clean_up_only_our_power() {
    for (powered, status, fail) in [
        (true, false, None),
        (false, true, None),
        (false, false, Some(Op::Tune)),
        (false, false, Some(Op::Powered)),
    ] {
        let fake = Fake::default();
        *fake.0.lock().unwrap() = Driver {
            powered,
            status,
            fail,
            ..Default::default()
        };
        let (mut s, sink) = setup(&fake);
        assert!(s.command(Command::Enable(config())).is_err());
        drop(s);
        let d = fake.0.lock().unwrap();
        assert_eq!(d.powered, powered);
        assert_eq!(
            d.calls.contains(&Op::PowerDown),
            status || fail == Some(Op::Tune)
        );
        assert!(sink.lines().is_empty());
    }
}
#[test]
fn peak_plateaus_and_wrap() {
    let mut scan = Scan::new(config(), Mode::Search);
    let peaks: Vec<_> = [-240, -190, -190, -180, -210, -170, -170, -240]
        .into_iter()
        .enumerate()
        .filter_map(|(i, r)| scan.sample(87500 + i as u32 * 100, Some(r), 100))
        .collect();
    assert_eq!(peaks, [87800, 88000]);
    for (from, dir, to) in [(87500, -1, 108000), (108000, 1, 87500)] {
        let c = StartupConfig {
            frequency_khz: from,
            ..config()
        };
        assert_eq!(scan::channels(c, Mode::Seek(dir))[0], to);
    }
}
#[test]
fn seek_scan_cancel_and_error_restore_once() {
    for dir in [-1, 1] {
        let fake = Fake::default();
        let (mut s, sink) = setup(&fake);
        s.command(Command::Enable(config())).unwrap();
        s.start_scan(Mode::Seek(dir)).unwrap();
        s.step();
        s.step();
        assert_eq!(s.config.frequency_khz, (98500 + dir * 100) as u32);
        assert_eq!(
            sink.take_lines()
                .iter()
                .filter(|l| l.contains("seek_done"))
                .count(),
            1
        );
        s.start_scan(Mode::Search).unwrap();
        while s.scan.is_some() {
            s.step()
        }
        let lines = sink.take_lines();
        assert_eq!(
            lines.iter().filter(|l| l.contains("search_done")).count(),
            1
        );
        assert!(lines.last().unwrap().contains("87500,98400,98600,108000"));
        for case in 0..3 {
            s.start_scan(Mode::Search).unwrap();
            assert_eq!(s.command(Command::Tune(90000)), Err(BUSY));
            s.step();
            match case {
                0 => {
                    s.command(Command::Cancel).unwrap();
                }
                1 => {
                    s.scan.as_mut().unwrap().deadline = Instant::now();
                    s.step()
                }
                _ => {
                    fake.0.lock().unwrap().fail = Some(Op::Probe);
                    s.step()
                }
            }
            s.command(Command::Cancel).unwrap();
            assert!(s.radio.rds && s.scan.is_none());
            let lines = sink.take_lines();
            assert_eq!(
                lines.iter().filter(|l| l.contains("search_failed")).count(),
                usize::from(case != 0)
            );
            assert!(!lines.iter().any(|l| l.contains("search_done")));
        }
    }
}
#[test]
fn decoded_packets_are_bounded_and_reset_on_pi_change() {
    let band = (87500, 108000);
    let mut decoder = rds::Decoder::default();
    let mut b = [0; 824];
    b[554..556].copy_from_slice(&0x114eu16.to_le_bytes());
    b[24..26].copy_from_slice(&0xd123u16.to_le_bytes());
    b[244] = 0xe0;
    b[27] = 31;
    b[28] = 1;
    b[30..32].copy_from_slice(&985u16.to_le_bytes());
    b[248..256].copy_from_slice(b"FM\x01RADIO");
    b[548] = 3;
    b[290..293].copy_from_slice(b"ABC");
    for len in [0, 555, 687, 689, 823] {
        assert!(decoder.parse(&b[..len], band).is_none())
    }
    let p = decoder.parse(&b, band).unwrap();
    assert_eq!(p, decoder.parse(&b[..688], band).unwrap());
    assert_eq!(p.ps.as_deref(), Some("FM RADIO"));
    assert_eq!(p.rt.as_deref(), Some("ABC"));
    assert_eq!(p.af_khz, Some(vec![98500]));
    assert_eq!(p.stereo, None);
    b[554..556].copy_from_slice(&0x0140u16.to_le_bytes());
    b[548] = 65;
    for n in [-1i16, 26] {
        b[28..30].copy_from_slice(&n.to_le_bytes());
        assert!(decoder.parse(&b, band).is_none())
    }
    b[548] = 0;
    assert_eq!(decoder.parse(&b, band).unwrap().rt.as_deref(), Some(""));
    b[554..556].copy_from_slice(&2u16.to_le_bytes());
    b[24] = 1;
    let reset = decoder.parse(&b, band).unwrap();
    assert_eq!(reset.country.as_deref(), Some(""));
    assert_eq!(reset.af_khz, Some(vec![]));
}
#[test]
fn read_backoff_metrics_and_stale_device() {
    let fake = Fake::default();
    let (mut s, sink) = setup(&fake);
    s.command(Command::Enable(config())).unwrap();
    assert_eq!(s.command(Command::Metric), Err(BUSY));
    s.settle = Instant::now();
    s.command(Command::Metric).unwrap();
    assert!(sink.take_lines().last().unwrap().contains("-68"));
    s.read_rds();
    assert!(s.next_read > Instant::now() + Duration::from_millis(400));
    fake.0.lock().unwrap().stale = true;
    s.read_rds();
    assert!(s.failed && sink.lines()[0].contains("disabled"));
}
#[test]
fn worker_lifecycle_and_open_denial() {
    let sink = RecordingEventSink::new();
    let mut b = MediaTekBackend::new(sink.clone());
    b.open = || Err(io::Error::from_raw_os_error(libc::EACCES));
    assert_eq!(b.init(), Err(IO));
    b.shutdown();
    b.open = || Ok(Box::new(Fake::default()));
    for _ in 0..2 {
        b.init().unwrap();
        b.enable(&config()).unwrap();
        b.search().unwrap();
        b.disable().unwrap();
        b.shutdown();
        assert_eq!(
            sink.take_lines()
                .iter()
                .filter(|l| l.contains("disabled"))
                .count(),
            1
        );
    }
}

#[test]
fn pointer_failure_is_not_a_legacy_fallback() {
    let fake = Fake::default();
    *fake.0.lock().unwrap() = Driver {
        scalar_error: Some(libc::EFAULT),
        reject_pointer: true,
        ..Default::default()
    };
    let (mut s, sink) = setup(&fake);
    assert_eq!(s.command(Command::Enable(config())), Err(IO));
    let d = fake.0.lock().unwrap();
    assert_eq!(d.stereo, [(false, 0), (true, 0)]);
    assert!(!d.powered && s.radio.abi.is_none() && sink.lines().is_empty());
}

#[test]
fn stop_waits_for_in_flight_read_before_closing() {
    let (tx, rx) = mpsc::channel();
    let fake = Fake::default();
    fake.0.lock().unwrap().read_started = Some(tx);
    let dev = fake.clone();
    let sink = RecordingEventSink::new();
    let worker = Worker::spawn(move || Ok(Box::new(dev.clone())), sink.clone()).unwrap();
    let b = MediaTekBackend::new(sink);
    *b.worker.lock().unwrap() = Some(worker);
    b.enable(&config()).unwrap();
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    b.disable().unwrap();
    let d = fake.0.lock().unwrap();
    assert_eq!(d.reads, 1);
    assert!(!d.powered);
    assert_eq!(d.calls.last(), Some(&Op::PowerDown));
    assert_eq!(Arc::strong_count(&fake.0), 1);
}

#[test]
fn factory_creation_is_passive() {
    let sink = RecordingEventSink::new();
    let b = crate::backend::factory::create_backend(BackendKind::MediaTek, sink.clone()).unwrap();
    assert_eq!(b.kind().as_str(), "mediatek");
    assert_eq!(b.kind() as i32, 5);
    assert_eq!(b.set_auto_af(true), Err(UNSUPPORTED));
    assert_eq!(b.set_antenna(1), Err(UNSUPPORTED));
    assert_eq!(b.set_power_mode(true), Err(UNSUPPORTED));
    assert!(sink.lines().is_empty());
}

#[test]
fn unexpected_powerup_copyback_stops_before_stereo() {
    let fake = Fake::default();
    fake.0.lock().unwrap().bad_echo = true;
    let (mut s, sink) = setup(&fake);
    assert_eq!(s.command(Command::Enable(config())), Err("ERR_MTK_ABI"));
    let d = fake.0.lock().unwrap();
    assert!(d.stereo.is_empty() && sink.lines().is_empty());
    assert_eq!(d.tunes.len(), 1);
    assert!(!d.powered);
}

#[test]
fn duplicate_rds_and_af_hints_do_not_publish_changes() {
    let sink = RecordingEventSink::new();
    let mut decoder = rds::Decoder::default();
    let band = (87500, 108000);
    let mut b = [0; 688];
    b[554] = 0x80;
    assert!(decoder.parse(&b, band).is_none());
    b[554] = 8;
    b[248..256].copy_from_slice(b"RADIO123");
    for _ in 0..2 {
        sink.send_radio_state_patch(&decoder.parse(&b, band).unwrap());
    }
    assert_eq!(sink.take_lines().len(), 1);
    b[554..556].copy_from_slice(&0x4000u16.to_le_bytes());
    assert_eq!(
        decoder.parse(&b, band),
        Some(RadioStatePatch::station_metadata_reset())
    );
}
