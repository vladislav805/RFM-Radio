use crate::backend::Backend;
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::Response;
use crate::radio::config::{
    SignalThreshold, StartupRegion, StereoMode, parse_spacing_khz, parse_startup_config,
};
use crate::radio::region::{MAX_SUPPORTED_FREQUENCY_KHZ, MIN_SUPPORTED_FREQUENCY_KHZ};
use crate::sys::android::set_audio_force_use;

const SRV_LOG: Logger = Logger::new("srv");

const RESPONSE_OK: &str = "ok";
const ERR_NO_ARG: &str = "ERR_IVD_FRQ";
const ERR_INVALID_CONFIG: &str = "ERR_IVD_CFG";
const ERR_UNKNOWN: &str = "ERR_UNK_CMD";
const ERR_UNSUPPORTED: &str = "ERR_UNSUPPORTED";

fn parse_strict_i32(value: &str) -> Option<i32> {
    if value.is_empty() || value.starts_with('+') {
        return None;
    }

    value.parse::<i32>().ok()
}

fn parse_bool_arg(value: &str) -> Option<bool> {
    match value {
        "0" | "false" => Some(false),
        "1" | "true" => Some(true),
        _ => None,
    }
}

fn parse_direction_arg(value: &str) -> Option<i32> {
    match parse_strict_i32(value)? {
        -1 => Some(-1),
        1 => Some(1),
        _ => None,
    }
}

fn parse_power_mode_arg(value: &str) -> Option<bool> {
    match value {
        "low" => Some(true),
        "normal" => Some(false),
        _ => None,
    }
}

fn map_backend_result(res: Result<(), &'static str>) -> Response {
    match res {
        Ok(()) => Response::ok(RESPONSE_OK),
        Err(err) => Response::err(err),
    }
}

pub trait CommandHost {
    fn backend(&self) -> Option<&dyn Backend>;
    fn shutdown_backend(&self);
    fn set_extended_signal_info(&self, _enabled: bool) {}
}

pub fn route_command(request: &str, host: &dyn CommandHost) -> Response {
    let args: Vec<&str> = request.split(' ').filter(|s| !s.is_empty()).collect();

    let Some(&cmd) = args.first() else {
        return Response::err(ERR_UNKNOWN);
    };

    match cmd {
        "init" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.init())
        }
        "enable" => {
            let config = match parse_startup_config(&args) {
                Ok(cfg) => cfg,
                Err(err) => {
                    log_msg!(SRV_LOG, "enable", "invalid config: {err}");
                    return Response::err(ERR_INVALID_CONFIG);
                }
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.enable(&config))
        }
        "disable" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.disable())
        }
        "shutdown" | "exit" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            host.shutdown_backend();
            Response::ok(RESPONSE_OK)
        }
        "setfreq" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(freq) = parse_strict_i32(args[1])
                .filter(|&f| {
                    (MIN_SUPPORTED_FREQUENCY_KHZ as i32..=MAX_SUPPORTED_FREQUENCY_KHZ as i32)
                        .contains(&f)
                })
                .map(|f| f as u32)
            else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_frequency(freq))
        }
        "jump" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(direction) = parse_direction_arg(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            match backend.jump(direction) {
                Ok(freq) => Response::ok(freq.to_string()),
                Err(err) => Response::err(err),
            }
        }
        "seekhw" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(direction) = parse_direction_arg(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.seek(direction))
        }
        "power_mode" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(low_power) = parse_power_mode_arg(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_power_mode(low_power))
        }
        "set_stereo" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(mode) = StereoMode::parse(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_stereo(mode))
        }
        "set_antenna" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(antenna) = parse_strict_i32(args[1]).filter(|&a| (0..=255).contains(&a))
            else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_antenna(antenna))
        }
        "set_region" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(region) = StartupRegion::parse(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_region(region))
        }
        "set_spacing" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(spacing_khz) = parse_spacing_khz(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_spacing(spacing_khz))
        }
        "searchhw" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.search())
        }
        "search_cancel" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.cancel_search())
        }
        "spectrum" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.start_spectrum())
        }
        "spectrum_cancel" => {
            if args.len() != 1 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.cancel_spectrum())
        }
        "auto_af" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(enabled) = parse_bool_arg(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_auto_af(enabled))
        }
        "slimbus" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(enabled) = parse_bool_arg(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_slimbus(enabled))
        }
        "set_soft_mute" => {
            let Some(enabled) = (args.len() == 2).then(|| parse_bool_arg(args[1])).flatten() else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_soft_mute(enabled))
        }
        "set_notch_filter" => {
            let mode = match args.as_slice() {
                [_, "0"] => 0,
                [_, "1"] => 1,
                [_, "2"] => 2,
                _ => return Response::err(ERR_INVALID_CONFIG),
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_notch_filter(mode))
        }
        "set_signal_threshold" => {
            let Some(threshold) = (args.len() == 2)
                .then(|| SignalThreshold::parse(args[1]))
                .flatten()
            else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_signal_threshold(threshold))
        }
        "set_volume" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 2 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(volume) = parse_strict_i32(args[1]).filter(|&v| (0..=15).contains(&v)) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_volume(volume))
        }
        "set_force_use" => {
            if args.len() < 3 {
                return Response::err(ERR_NO_ARG);
            }

            if args.len() != 3 {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(usage) = parse_strict_i32(args[1]).filter(|&v| v >= 0) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(config) = parse_strict_i32(args[2]).filter(|&v| v >= 0) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            map_backend_result(set_audio_force_use(usage, config))
        }
        "extended_signal_info" => {
            let Some(enabled) = (args.len() == 2).then(|| parse_bool_arg(args[1])).flatten() else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            host.set_extended_signal_info(enabled);
            Response::ok(RESPONSE_OK)
        }
        _ => Response::err(ERR_UNKNOWN),
    }
}
