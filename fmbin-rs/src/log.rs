use std::fmt;
use std::io::{self, Write};

#[derive(Clone, Copy, Debug)]
pub struct Logger {
    prefix: &'static str,
}

impl Logger {
    pub const fn new(prefix: &'static str) -> Self {
        Self { prefix }
    }

    pub fn write_fmt(&self, scope: &str, args: fmt::Arguments<'_>) {
        let mut stderr = io::stderr().lock();
        let _ = writeln!(stderr, "{}/{:<7}: {}", self.prefix, scope, args);
    }
}

#[macro_export]
macro_rules! log_msg {
    ($logger:expr, $scope:expr, $($arg:tt)*) => {
        $logger.write_fmt($scope, format_args!($($arg)*))
    };
}
