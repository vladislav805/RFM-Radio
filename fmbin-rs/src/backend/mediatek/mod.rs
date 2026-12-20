//! Built-in MediaTek /dev/fm. A single worker owns the device from init to close.
mod device;
mod rds;
mod scan;
#[cfg(test)]
mod tests;

use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::{EventSink, MetricPatch, RadioStatePatch};
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion};
use crate::radio::region::get_region_profile;
use crate::sys::{
    mediatek_abi::{self, Device, Op},
    signal,
};
use device::{Radio, bounds};
use scan::{Mode, Scan};
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LOG: Logger = Logger::new("mediatek");
const UNSUPPORTED: &str = "ERR_UNSUPPORTED";
const BUSY: &str = "ERR_BUSY";
const INVALID: &str = "ERR_IVD_CFG";
const IO: &str = "ERR_MTK_IO";
const CANCELLED: &str = "cancelled";
const SETTLE: Duration = Duration::from_millis(300);

enum Command {
    Init,
    Enable(StartupConfig),
    Stop,
    Tune(u32),
    Jump(i32),
    Region(StartupRegion),
    Spacing(i32),
    Stereo(bool),
    Scan(Mode),
    Cancel,
    Metric,
}

struct Session {
    radio: Radio,
    sink: Arc<dyn EventSink>,
    config: StartupConfig,
    scan: Option<Scan>,
    decoder: rds::Decoder,
    settle: Instant,
    next_read: Instant,
    failed: bool,
    last_packet_len: Option<usize>,
}

impl Session {
    fn new(radio: Radio, sink: Arc<dyn EventSink>) -> Self {
        Self {
            radio,
            sink,
            config: StartupConfig::default(),
            scan: None,
            decoder: rds::Decoder::default(),
            settle: Instant::now(),
            next_read: Instant::now(),
            failed: false,
            last_packet_len: None,
        }
    }
    fn station(&mut self, c: StartupConfig) {
        self.config = c;
        self.decoder = rds::Decoder::default();
        self.settle = Instant::now() + SETTLE;
        self.next_read = self.settle;
        let mut p = RadioStatePatch::station_metadata_reset();
        p.frequency_khz = Some(c.frequency_khz as i32);
        p.rmssi = MetricPatch::Clear;
        p.sinr = MetricPatch::Clear;
        self.sink.send_radio_state_patch(&p);
    }

    fn read_rds(&mut self) {
        let mut buf = [0u8; 1024];
        match self.radio.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                if self.last_packet_len != Some(n) {
                    log_msg!(
                        LOG,
                        "rds",
                        "packet bytes={n} supported={}",
                        matches!(n, 688 | 824)
                    );
                    self.last_packet_len = Some(n);
                }
                if let Some(p) = self.decoder.parse(&buf[..n], bounds(self.config.region)) {
                    self.sink.send_radio_state_patch(&p);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => {
                log_msg!(LOG, "rds", "read failed: {e}");
                self.failed = true;
                self.sink.send_native_event("disabled");
            }
        }
        self.next_read = Instant::now() + Duration::from_millis(500);
    }

    fn command(&mut self, cmd: Command) -> BackendResult<u32> {
        let mut c = self.config;
        match cmd {
            Command::Init => return Ok(0),
            Command::Stop => {
                self.scan = None;
                self.radio.stop()?;
                if c.frequency_khz != 0 {
                    self.sink.send_native_event("disabled");
                }
                return Ok(0);
            }
            Command::Cancel => {
                self.finish_scan(Err(CANCELLED));
                return Ok(0);
            }
            _ if self.scan.is_some() => return Err(BUSY),
            Command::Enable(cfg) => {
                if c.frequency_khz != 0 {
                    return Err(BUSY);
                }
                if let Err(e) = self.radio.enable(cfg) {
                    log_msg!(LOG, "enable", "failed: {e}");
                    let _ = self.radio.stop();
                    return Err(e);
                }
                self.station(cfg);
                return Ok(0);
            }
            _ if c.frequency_khz == 0 => return Err("ERR_DISABLED"),
            Command::Tune(f) => c.frequency_khz = f,
            Command::Jump(dir) => {
                c.frequency_khz = *scan::channels(c, Mode::Seek(dir)).first().ok_or(INVALID)?
            }
            Command::Region(r) => {
                c.region = r;
                let (lo, hi) = bounds(r);
                c.frequency_khz = c.frequency_khz.clamp(lo, hi);
            }
            Command::Spacing(s) => c.spacing_khz = s,
            Command::Stereo(enabled) => {
                self.radio.stereo(enabled)?;
                self.config.stereo = enabled;
                return Ok(0);
            }
            Command::Scan(mode) => {
                self.start_scan(mode)?;
                return Ok(0);
            }
            Command::Metric => {
                if Instant::now() < self.settle {
                    return Err(BUSY);
                }
                let raw = self.radio.word(Op::Rssi, 0)?;
                if !(-128..=127).contains(&raw) {
                    return Err(IO);
                }
                let mut patch = RadioStatePatch::empty();
                patch.rmssi = MetricPatch::Value(raw);
                self.sink.send_radio_state_patch(&patch);
                return Ok(0);
            }
        }
        if get_region_profile(c.region).emphasis != get_region_profile(self.config.region).emphasis
            && self
                .radio
                .abi
                .is_some_and(|abi| abi.layout == device::Layout::Deemphasis)
        {
            if let Err(e) = self.radio.restart(c) {
                self.failed = true;
                self.sink.send_native_event("disabled");
                return Err(e);
            }
        } else {
            self.radio.tune(c)?;
        }
        self.station(c);
        Ok(c.frequency_khz)
    }
}

type Request = (Command, mpsc::Sender<BackendResult<u32>>);
type Open = fn() -> io::Result<Box<dyn Device>>;

struct InterruptTarget {
    thread: signal::ThreadHandle,
    reading: bool,
}

struct Worker {
    tx: mpsc::Sender<Request>,
    handle: JoinHandle<()>,
    interrupt: Arc<Mutex<Option<InterruptTarget>>>,
}

impl Worker {
    fn spawn(
        open: impl Fn() -> io::Result<Box<dyn Device>> + Send + 'static,
        sink: Arc<dyn EventSink>,
    ) -> BackendResult<Self> {
        let (tx, rx) = mpsc::channel::<Request>();
        let interrupt = Arc::new(Mutex::new(None));
        let id = interrupt.clone();
        let handle = thread::Builder::new()
            .name("mtk-fm".into())
            .spawn(move || {
                signal::install_event_interrupt_handler();
                signal::unblock_event_interrupt_signal();
                *id.lock().unwrap() = Some(InterruptTarget {
                    thread: signal::current_thread_handle(),
                    reading: false,
                });
                let mut session: Option<Session> = None;
                loop {
                    let wait = match &session {
                        Some(s) if s.failed => break,
                        Some(s) if s.scan.is_some() => Duration::ZERO,
                        Some(s) if s.radio.rds => {
                            s.next_read.saturating_duration_since(Instant::now())
                        }
                        _ => Duration::from_secs(60),
                    };
                    match rx.recv_timeout(wait) {
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Some(s) = &mut session {
                                if s.scan.is_some() {
                                    s.step()
                                } else if s.radio.rds {
                                    id.lock().unwrap().as_mut().unwrap().reading = true;
                                    s.read_rds();
                                    id.lock().unwrap().as_mut().unwrap().reading = false;
                                }
                            }
                        }
                        Ok((cmd, reply)) => {
                            let stop = matches!(cmd, Command::Stop);
                            if session.is_none() && !stop {
                                if !matches!(cmd, Command::Init | Command::Enable(_)) {
                                    let _ = reply.send(Err("ERR_DISABLED"));
                                    continue;
                                }
                                match open()
                                    .map_err(|e| {
                                        log_msg!(LOG, "open", "/dev/fm: {e}");
                                        IO
                                    })
                                    .and_then(Radio::identify)
                                {
                                    Ok(r) => session = Some(Session::new(r, sink.clone())),
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                        continue;
                                    }
                                }
                            }
                            let enabling = matches!(cmd, Command::Enable(_));
                            let result = session.as_mut().map_or(Ok(0), |s| s.command(cmd));
                            // Release the FD after an unsuccessful startup, including a busy chip.
                            if stop || (enabling && result.is_err() && result != Err(BUSY)) {
                                drop(session.take());
                            }
                            if reply.send(result).is_err() || stop {
                                break;
                            }
                        }
                    }
                }
                drop(session);
                *id.lock().unwrap() = None;
            })
            .map_err(|_| IO)?;
        Ok(Self {
            tx,
            handle,
            interrupt,
        })
    }
}

pub struct MediaTekBackend {
    worker: Mutex<Option<Worker>>,
    sink: Arc<dyn EventSink>,
    open: Open,
}

impl MediaTekBackend {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self {
            worker: Mutex::new(None),
            sink,
            open: mediatek_abi::open,
        }
    }

    fn send(&self, cmd: Command) -> BackendResult<u32> {
        let mut slot = self.worker.lock().unwrap();
        if slot.as_ref().is_some_and(|w| w.handle.is_finished()) {
            let _ = slot.take().unwrap().handle.join();
        }
        let stop = matches!(cmd, Command::Stop);
        if slot.is_none() {
            if stop {
                return Ok(0);
            }
            if !matches!(cmd, Command::Init | Command::Enable(_)) {
                return Err("ERR_DISABLED");
            }
            *slot = Some(Worker::spawn(self.open, self.sink.clone())?);
        }
        let w = slot.as_ref().unwrap();
        let (tx, rx) = mpsc::channel();
        let timeout = if matches!(cmd, Command::Init | Command::Enable(_) | Command::Region(_)) {
            8
        } else {
            2
        };
        w.tx.send((cmd, tx)).map_err(|_| IO)?;
        // A few older kernels ignore O_NONBLOCK for RDS. Wake a blocked
        // read promptly, but let in-flight control ioctls finish normally.
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let response = loop {
            match rx.recv_timeout(Duration::from_millis(75)) {
                Ok(r) => break r,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(IO),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let expired = Instant::now() >= deadline;
                    if let Some(target) = w.interrupt.lock().unwrap().as_ref()
                        && (target.reading || expired)
                    {
                        signal::interrupt_thread(target.thread)
                    }
                    if expired {
                        log_msg!(LOG, "worker", "command timed out");
                        return Err(IO);
                    }
                }
            }
        };
        if stop {
            let _ = slot.take().unwrap().handle.join();
        }
        response
    }
}
impl Drop for MediaTekBackend {
    fn drop(&mut self) {
        self.shutdown()
    }
}
impl Backend for MediaTekBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::MediaTek
    }
    fn init(&self) -> BackendResult {
        self.send(Command::Init).map(drop)
    }
    fn enable(&self, c: &StartupConfig) -> BackendResult {
        self.send(Command::Enable(*c)).map(drop)
    }
    fn disable(&self) -> BackendResult {
        self.send(Command::Stop).map(drop)
    }
    fn shutdown(&self) {
        let _ = self.disable();
    }
    fn set_frequency(&self, f: u32) -> BackendResult {
        self.send(Command::Tune(f)).map(drop)
    }
    fn jump(&self, d: i32) -> BackendResult<u32> {
        self.send(Command::Jump(d))
    }
    fn seek(&self, d: i32) -> BackendResult {
        self.send(Command::Scan(Mode::Seek(d))).map(drop)
    }
    fn search(&self) -> BackendResult {
        self.send(Command::Scan(Mode::Search)).map(drop)
    }
    fn cancel_search(&self) -> BackendResult {
        self.send(Command::Cancel).map(drop)
    }
    fn set_region(&self, r: StartupRegion) -> BackendResult {
        self.send(Command::Region(r)).map(drop)
    }
    fn set_spacing(&self, s: i32) -> BackendResult {
        self.send(Command::Spacing(s)).map(drop)
    }
    fn set_stereo(&self, v: bool) -> BackendResult {
        self.send(Command::Stereo(v)).map(drop)
    }
    fn request_signal_metric(&self) -> bool {
        self.send(Command::Metric).is_ok()
    }
    fn set_volume(&self, _: i32) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_antenna(&self, _: i32) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_notch_filter(&self, _: i32) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_soft_mute(&self, _: bool) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_auto_af(&self, _: bool) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_power_mode(&self, _: bool) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_signal_threshold(&self, _: SignalThreshold) -> BackendResult {
        Err(UNSUPPORTED)
    }
    fn set_slimbus(&self, _: bool) -> BackendResult {
        Err(UNSUPPORTED)
    }
}
