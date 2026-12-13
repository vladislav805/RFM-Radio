#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include <mutex>
#include <string>

#include "ctl_json.h"
#include "ctl_protocol.h"
#include "ctl_server.h"
#include "monotonic_clock.h"
#include "periodic_deadline.h"

namespace {

std::mutex g_state_lock;
std::mutex g_output_lock;
RadioStateJsonCache g_last_state;
volatile sig_atomic_t g_stop_requested = 0;

constexpr int kServerLogIn = 0;
constexpr int kServerLogOut = 1;

constexpr uint64_t kRmssiPollIntervalMs = 2000;
constexpr size_t kMaxPendingInputBytes = 4096;

void server_log(const char *scope, const int type, const char *fmt, ...) {
    fprintf(stderr, "srv/%-7s%s ", scope, type == kServerLogIn ? ">" : "<");

    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);

    fprintf(stderr, "\n");
}

void stop_signal_handler(int /*signal*/) {
    g_stop_requested = 1;
}

void configure_process_lifecycle() {
    struct sigaction stop_action = {};
    stop_action.sa_handler = stop_signal_handler;
    sigemptyset(&stop_action.sa_mask);
    sigaction(SIGTERM, &stop_action, nullptr);
    sigaction(SIGHUP, &stop_action, nullptr);

    struct sigaction pipe_action = {};
    pipe_action.sa_handler = SIG_IGN;
    sigemptyset(&pipe_action.sa_mask);
    sigaction(SIGPIPE, &pipe_action, nullptr);

}

bool write_protocol_message(const std::string &json) {
    if (json.empty()) {
        return false;
    }

    const std::string framed = json + '\n';
    std::lock_guard<std::mutex> lock(g_output_lock);

    size_t written = 0;
    while (written < framed.size()) {
        const ssize_t result = write(STDOUT_FILENO, framed.data() + written, framed.size() - written);
        if (result > 0) {
            written += static_cast<size_t>(result);
            continue;
        }
        if (result < 0 && errno == EINTR) {
            continue;
        }

        return false;
    }

    return true;
}

bool send_json_message(const std::string &json) {
    server_log("send", kServerLogOut, "%s", json.c_str());
    return write_protocol_message(json);
}

} // namespace

int init_server(
        fm_srv_callback request_callback,
        void (*poll_signal_metric)(void),
        const char *backend_name
) {
    if (request_callback == nullptr || poll_signal_metric == nullptr) {
        return -1;
    }

    configure_process_lifecycle();
    if (g_stop_requested || !write_protocol_message(build_ready_json(static_cast<int>(getpid()), backend_name))) {
        return -2;
    }

    PeriodicDeadline rmssi_deadline(kRmssiPollIntervalMs, monotonic_ms);
    struct pollfd descriptor = {STDIN_FILENO, POLLIN, 0};
    std::string pending_input;

    while (!g_stop_requested) {
        descriptor.revents = 0;

        const int ready = poll(&descriptor, 1, rmssi_deadline.remaining_ms());

        if (ready < 0) {
            if (errno != EINTR) {
                server_log("error", kServerLogIn, "stdin poll failed: %s", strerror(errno));
                break;
            }
            continue;
        }

        if (ready == 0) {
            // A zero result is a timeout, not a socket error.
            poll_signal_metric();
            rmssi_deadline.restart();
            continue;
        }

        if ((descriptor.revents & (POLLERR | POLLNVAL)) != 0) {
            server_log("owner", kServerLogIn, "stdin unavailable revents=0x%x", descriptor.revents);
            break;
        }

        if ((descriptor.revents & (POLLIN | POLLHUP)) == 0) {
            continue;
        }

        char input[512];
        const ssize_t count = read(STDIN_FILENO, input, sizeof(input));
        if (count == 0) {
            server_log("owner", kServerLogIn, "stdin closed");
            break;
        }
        if (count < 0) {
            if (errno == EINTR) {
                continue;
            }
            server_log("error", kServerLogIn, "stdin read failed: %s", strerror(errno));
            break;
        }

        pending_input.append(input, static_cast<size_t>(count));
        if (pending_input.size() > kMaxPendingInputBytes) {
            server_log("error", kServerLogIn, "unterminated input exceeds %zu bytes", kMaxPendingInputBytes);
            break;
        }

        size_t newline = std::string::npos;
        while ((newline = pending_input.find('\n')) != std::string::npos) {
            std::string line = pending_input.substr(0, newline);
            pending_input.erase(0, newline + 1);
            if (!line.empty() && line.back() == '\r') {
                line.pop_back();
            }

            ControlRequest request;
            if (!parse_control_request_line(line, &request)) {
                server_log("error", kServerLogIn, "invalid control frame");
                continue;
            }

            server_log("recv", kServerLogIn, "id=%llu command=%s",
                    static_cast<unsigned long long>(request.id), request.command.c_str());
            const bool should_stop = request.command == "shutdown" || request.command == "exit";
            response_t response = request_callback(request.command.c_str());
            if (!write_protocol_message(build_response_json(request.id, response))) {
                g_stop_requested = 1;
                break;
            }

            if (should_stop) {
                g_stop_requested = 1;
                break;
            }

            if (rmssi_deadline.is_due()) {
                poll_signal_metric();
                rmssi_deadline.restart();
            }
        }
    }

    return 0;
}

radio_state_patch_t radio_state_patch_empty(void) {
    radio_state_patch_t patch{};

    patch.frequency_khz = RADIO_PATCH_ABSENT_INT;
    patch.ps = patch.rt = patch.pi = patch.country = nullptr;
    patch.pty = RADIO_PATCH_ABSENT_INT;
    patch.ptyn = nullptr;
    patch.ct = nullptr;
    patch.tp = RADIO_PATCH_ABSENT_INT;
    patch.ta = RADIO_PATCH_ABSENT_INT;
    patch.ms = nullptr;
    patch.af_khz = nullptr;
    patch.af_count = RADIO_PATCH_ABSENT_INT;
    patch.stereo = RADIO_PATCH_ABSENT_INT;
    patch.rmssi = RADIO_PATCH_ABSENT_METRIC;
    patch.sinr = RADIO_PATCH_ABSENT_METRIC;

    return patch;
}

radio_state_patch_t make_station_metadata_reset_patch(void) {
    radio_state_patch_t patch = radio_state_patch_empty();
    patch.ps = "";
    patch.rt = "";
    patch.pi = "";
    patch.country = "";
    patch.pty = 0;
    patch.ptyn = "";
    patch.ct = "";
    patch.tp = 0;
    patch.ta = 0;
    patch.ms = "";
    patch.af_count = 0;

    for (auto &value : patch.rt_plus) {
        value = "";
    }

    return patch;
}

bool send_radio_state_patch(const radio_state_patch_t *patch) {
    if (patch == nullptr) {
        return false;
    }

    std::lock_guard<std::mutex> lock(g_state_lock);
    std::string json;
    if (!build_radio_state_patch_json(g_last_state, patch, &json)) {
        return false;
    }

    const bool ok = send_json_message(json);
    if (ok) {
        apply_radio_state_patch(&g_last_state, patch);
    }

    return ok;
}

bool send_native_event(const char *type) {
    const std::string json = build_native_event_json(type);
    if (json.empty()) {
        return false;
    }
    return send_json_message(json);
}

bool send_search_progress(int count) {
    std::string json;
    if (!build_search_progress_json(count, &json)) {
        return false;
    }
    return send_json_message(json);
}

bool send_search_done(const int *frequencies_khz, int count) {
    std::string json;
    if (!build_search_done_json(frequencies_khz, count, &json)) {
        return false;
    }
    return send_json_message(json);
}

void reset_ctl_server_state_for_test(void) {
    std::lock_guard<std::mutex> lock(g_state_lock);
    g_last_state = RadioStateJsonCache();
}
