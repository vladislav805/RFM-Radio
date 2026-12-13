#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlRequest {
    pub id: u64,
    pub command: String,
}

pub fn parse_control_request_line(line: &str) -> Option<ControlRequest> {
    let (id_str, command) = line.split_once('\t')?;

    if id_str.is_empty() || command.is_empty() || id_str.starts_with('+') {
        return None;
    }

    let id: u64 = id_str.parse().ok()?;

    if id == 0 {
        return None;
    }

    if command.contains(['\0', '\n', '\r']) {
        return None;
    }

    Some(ControlRequest {
        id,
        command: command.to_owned(),
    })
}
