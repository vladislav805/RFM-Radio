use std::env;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use fmbin::backend::factory::{create_backend, detect_backend_kind};
use fmbin::backend::{Backend, BackendKind};
use fmbin::protocol::command::{CommandHost, route_command};
use fmbin::protocol::state::EventSink;
use fmbin::protocol::stdio::{StdioEventSink, run_stdio_loop};
use fmbin::sys::signal;

const QCOM_SHUTDOWN_SETTLE_DELAY: Duration = Duration::from_millis(300);
const NORMAL_SIGNAL_POLL_INTERVAL_MS: u64 = 2000;
const EXTENDED_SIGNAL_POLL_INTERVAL_MS: u64 = 350;

/// Process-global holder for the lazily instantiated FM backend.
///
/// Backend selection runs once at startup: the device cannot switch between V4L2
/// and FM HAL while the bridge is running.
struct ProcessHost {
    kind: BackendKind,
    sink: Arc<dyn EventSink>,
    backend: OnceLock<Option<Box<dyn Backend>>>,
    shutdown_done: AtomicBool,
    extended_signal_info: AtomicBool,
}

impl ProcessHost {
    fn new(kind: BackendKind, sink: Arc<dyn EventSink>) -> Self {
        Self {
            kind,
            sink,
            backend: OnceLock::new(),
            shutdown_done: AtomicBool::new(false),
            extended_signal_info: AtomicBool::new(false),
        }
    }

    fn signal_poll_interval_ms(&self) -> u64 {
        if self.extended_signal_info.load(Ordering::Acquire) {
            EXTENDED_SIGNAL_POLL_INTERVAL_MS
        } else {
            NORMAL_SIGNAL_POLL_INTERVAL_MS
        }
    }

    fn current_backend(&self) -> Option<&dyn Backend> {
        self.backend.get().and_then(|opt| opt.as_deref())
    }

    fn ensure_backend(&self) -> Option<&dyn Backend> {
        self.backend
            .get_or_init(|| create_backend(self.kind, Arc::clone(&self.sink)))
            .as_deref()
    }

    fn shutdown_once(&self) {
        let already_done = self.shutdown_done.swap(true, Ordering::AcqRel);

        if already_done {
            return;
        }

        if let Some(backend) = self.current_backend() {
            backend.shutdown();
        }
    }
}

impl CommandHost for ProcessHost {
    fn backend(&self) -> Option<&dyn Backend> {
        self.ensure_backend()
    }

    fn shutdown_backend(&self) {
        self.shutdown_once();
    }

    fn set_extended_signal_info(&self, enabled: bool) {
        self.extended_signal_info.store(enabled, Ordering::Release);

        if let Some(backend) = self.current_backend() {
            backend.set_extended_signal_info(enabled);
        }
    }
}

fn shutdown_and_exit(host: &ProcessHost, exit_code: i32) {
    let active_kind = host.current_backend().map(Backend::kind);
    let was_shutdown = host.shutdown_done.load(Ordering::Acquire);
    let is_qcom_v4l2 = matches!(
        active_kind,
        Some(BackendKind::V4l2Qcom | BackendKind::V4l2Rtc6226)
    );
    let needs_shutdown_settle = !was_shutdown && is_qcom_v4l2;

    host.shutdown_once();

    if needs_shutdown_settle {
        thread::sleep(QCOM_SHUTDOWN_SETTLE_DELAY);
    }

    let is_hci_qcom = active_kind == Some(BackendKind::HciQcom);

    if is_hci_qcom {
        // Some Qualcomm libfm-hci builds leave a joinable std::thread in their
        // global fm_hci_t even after FM OFF and the worker's exit. Normal exit
        // runs its destructor and aborts. Backend cleanup and protocol writes
        // are already complete; bypass vendor static destructors here.
        let _ = io::stdout().flush();
        let _ = io::stderr().flush();
        signal::exit_immediately(exit_code);
    }

    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

fn main() {
    let backend_kind = detect_backend_kind();

    // Onboarding wizard invokes `fmbin --probe` to discover hardware support without entering the loop.
    let is_probe = env::args().nth(1).as_deref() == Some("--probe");

    if is_probe {
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{}", backend_kind.as_str());
        let _ = stdout.flush();
        return;
    }

    let sink = StdioEventSink::new();
    let host = ProcessHost::new(backend_kind, sink.clone());

    let result = run_stdio_loop(
        &sink,
        backend_kind.as_str(),
        |request| route_command(request, &host),
        || {
            if let Some(backend) = host.current_backend() {
                backend.request_signal_metric();
            }
        },
        || host.signal_poll_interval_ms(),
    );

    let exit_code = if result.is_ok() { 0 } else { 1 };
    shutdown_and_exit(&host, exit_code);
}
