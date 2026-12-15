use crate::backend::Backend;
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::Response;
use crate::radio::config::{
    SignalThreshold, StartupRegion, parse_spacing_khz, parse_startup_config,
};
use crate::sys::android::set_audio_force_use;

const SRV_LOG: Logger = Logger::new("srv");

const RESPONSE_OK: &str = "ok";
const ERR_NO_ARG: &str = "ERR_IVD_FRQ";
const ERR_INVALID_CONFIG: &str = "ERR_IVD_CFG";
const ERR_UNKNOWN: &str = "ERR_UNK_CMD";
const ERR_UNSUPPORTED: &str = "ERR_UNSUPPORTED";

fn parse_int_arg(args: &[&str], index: usize, fallback: i32) -> i32 {
    args.get(index)
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(fallback)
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
            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.disable())
        }
        "shutdown" | "exit" => {
            host.shutdown_backend();
            Response::ok(RESPONSE_OK)
        }
        "setfreq" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            let freq = parse_int_arg(&args, 1, 0) as u32;
            map_backend_result(backend.set_frequency(freq))
        }
        "jump" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            let direction = parse_int_arg(&args, 1, 1);

            match backend.jump(direction) {
                Ok(freq) => Response::ok(freq.to_string()),
                Err(err) => Response::err(err),
            }
        }
        "seekhw" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            let direction = parse_int_arg(&args, 1, 1);
            map_backend_result(backend.seek(direction))
        }
        "power_mode" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_power_mode(args[1] == "low"))
        }
        "set_stereo" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_stereo(parse_int_arg(&args, 1, 0) == 1))
        }
        "set_antenna" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_antenna(parse_int_arg(&args, 1, 0)))
        }
        "set_region" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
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

            let Some(spacing_khz) = parse_spacing_khz(args[1]) else {
                return Response::err(ERR_INVALID_CONFIG);
            };

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_spacing(spacing_khz))
        }
        "searchhw" => {
            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.search())
        }
        "search_cancel" => {
            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.cancel_search())
        }
        "auto_af" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_auto_af(parse_int_arg(&args, 1, 0) == 1))
        }
        "slimbus" => {
            if args.len() < 2 {
                return Response::err(ERR_NO_ARG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_slimbus(parse_int_arg(&args, 1, 0) == 1))
        }
        "set_soft_mute" => {
            if args.len() != 2 || (args[1] != "0" && args[1] != "1") {
                return Response::err(ERR_INVALID_CONFIG);
            }

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_soft_mute(args[1] == "1"))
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

            let Some(backend) = host.backend() else {
                return Response::err(ERR_UNSUPPORTED);
            };

            map_backend_result(backend.set_volume(parse_int_arg(&args, 1, 15)))
        }
        "set_force_use" => {
            if args.len() < 3 {
                return Response::err(ERR_NO_ARG);
            }

            let usage = parse_int_arg(&args, 1, 0);
            let config = parse_int_arg(&args, 2, 0);

            map_backend_result(set_audio_force_use(usage, config))
        }
        "extended_signal_info" => {
            if args.len() != 2 || (args[1] != "0" && args[1] != "1") {
                return Response::err(ERR_INVALID_CONFIG);
            }

            host.set_extended_signal_info(args[1] == "1");
            Response::ok(RESPONSE_OK)
        }
        _ => Response::err(ERR_UNKNOWN),
    }
}
