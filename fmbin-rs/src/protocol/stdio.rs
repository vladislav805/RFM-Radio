use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crate::protocol::frame::parse_control_request_line;
use crate::protocol::json;
use crate::protocol::state::{EventSink, RadioStateCache, RadioStatePatch, Response};
use crate::radio::deadline::{PeriodicDeadline, monotonic_ms};
use crate::sys::signal;

const MAX_PENDING_INPUT_BYTES: usize = 4096;

fn stdio_log(scope: &str, incoming: bool, msg: std::fmt::Arguments<'_>) {
    let dir = if incoming { ">" } else { "<" };
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "srv/{scope:<7}{dir} {msg}");
}

/// Process-level stdio protocol sink: deduplicates state patches and serializes
/// newline-delimited JSON frames to stdout under stdout's lock.
pub struct StdioEventSink {
    state: Mutex<RadioStateCache>,
}

impl StdioEventSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RadioStateCache::default()),
        })
    }

    pub fn write_protocol_message(&self, json: &str) -> bool {
        if json.is_empty() {
            return false;
        }

        let mut stdout = io::stdout().lock();
        stdout.write_all(json.as_bytes()).is_ok()
            && stdout.write_all(b"\n").is_ok()
            && stdout.flush().is_ok()
    }

    fn send_json_message(&self, json: &str) -> bool {
        stdio_log("send", false, format_args!("{json}"));
        self.write_protocol_message(json)
    }
}

impl EventSink for StdioEventSink {
    fn send_radio_state_patch(&self, patch: &RadioStatePatch) -> bool {
        let mut cache = self.state.lock().unwrap_or_else(|e| e.into_inner());

        let Some(json) = json::build_radio_state_patch_json(&cache, patch) else {
            return false;
        };

        let ok = self.send_json_message(&json);

        if ok {
            cache.apply(patch);
        }

        ok
    }

    fn send_native_event(&self, event_type: &str) -> bool {
        let Some(json) = json::build_native_event_json(event_type) else {
            return false;
        };

        self.send_json_message(&json)
    }

    fn send_search_progress(&self, count: usize) -> bool {
        let json = json::build_search_progress_json(count);
        self.send_json_message(&json)
    }

    fn send_search_done(&self, frequencies_khz: &[i32]) -> bool {
        let json = json::build_search_done_json(frequencies_khz);
        self.send_json_message(&json)
    }
}

pub fn run_stdio_loop<FReq, FPoll, FInterval>(
    sink: &StdioEventSink,
    backend_name: &str,
    mut handle_request: FReq,
    mut poll_signal_metric: FPoll,
    mut poll_interval_ms: FInterval,
) -> Result<(), i32>
where
    FReq: FnMut(&str) -> Response,
    FPoll: FnMut(),
    FInterval: FnMut() -> u64,
{
    signal::configure_process_lifecycle();

    let pid = std::process::id() as i32;
    let ready_json = json::build_ready_json(pid, Some(backend_name));
    let ready_sent = !signal::stop_requested() && sink.write_protocol_message(&ready_json);

    if !ready_sent {
        return Err(-2);
    }

    let mut rmssi_deadline = PeriodicDeadline::new(poll_interval_ms().max(1), monotonic_ms);
    let mut pending_input = Vec::<u8>::with_capacity(512);
    let mut read_buf = [0u8; 512];

    while !signal::stop_requested() {
        let desired_interval = poll_interval_ms();

        if desired_interval != rmssi_deadline.interval_ms() {
            rmssi_deadline.set_interval_ms(desired_interval);
        }

        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, rmssi_deadline.remaining_ms()) };

        if ready < 0 {
            let err = io::Error::last_os_error();

            if err.raw_os_error() != Some(libc::EINTR) {
                stdio_log("error", true, format_args!("stdin poll failed: {err}"));
                break;
            }

            continue;
        }

        if ready == 0 {
            poll_signal_metric();
            rmssi_deadline.restart();
            continue;
        }

        if (pfd.revents & (libc::POLLERR | libc::POLLNVAL)) != 0 {
            stdio_log(
                "owner",
                true,
                format_args!("stdin unavailable revents=0x{:x}", pfd.revents),
            );
            break;
        }

        if (pfd.revents & (libc::POLLIN | libc::POLLHUP)) == 0 {
            continue;
        }

        let count = unsafe {
            libc::read(
                libc::STDIN_FILENO,
                read_buf.as_mut_ptr().cast(),
                read_buf.len(),
            )
        };

        if count == 0 {
            stdio_log("owner", true, format_args!("stdin closed"));
            break;
        }

        if count < 0 {
            let err = io::Error::last_os_error();

            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }

            stdio_log("error", true, format_args!("stdin read failed: {err}"));
            break;
        }

        pending_input.extend_from_slice(&read_buf[..count as usize]);

        if pending_input.len() > MAX_PENDING_INPUT_BYTES {
            stdio_log(
                "error",
                true,
                format_args!("unterminated input exceeds {MAX_PENDING_INPUT_BYTES} bytes"),
            );
            break;
        }

        while let Some(newline) = pending_input.iter().position(|&b| b == b'\n') {
            let mut line_bytes: Vec<u8> = pending_input.drain(..=newline).collect();
            line_bytes.pop(); // drop '\n'

            if line_bytes.last() == Some(&b'\r') {
                line_bytes.pop();
            }

            let Ok(line) = String::from_utf8(line_bytes) else {
                stdio_log("error", true, format_args!("invalid control frame"));
                continue;
            };

            let Some(request) = parse_control_request_line(&line) else {
                stdio_log("error", true, format_args!("invalid control frame"));
                continue;
            };

            stdio_log(
                "recv",
                true,
                format_args!("id={} command={}", request.id, request.command),
            );
            let should_stop = request.command == "shutdown" || request.command == "exit";
            let response = handle_request(&request.command);

            if !sink.write_protocol_message(&json::build_response_json(request.id, &response)) {
                signal::request_stop();
                break;
            }

            if should_stop {
                signal::request_stop();
                break;
            }

            let desired_interval = poll_interval_ms();

            if desired_interval != rmssi_deadline.interval_ms() {
                rmssi_deadline.set_interval_ms(desired_interval);
            }

            if rmssi_deadline.is_due() {
                poll_signal_metric();
                rmssi_deadline.restart();
            }
        }
    }

    Ok(())
}
