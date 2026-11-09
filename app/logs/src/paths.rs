//! Where the logs are written and which ports carry them

use std::path::PathBuf;

/// The files the receiver writes and the other tools read
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub syslog: PathBuf,
    pub program: PathBuf,
    /// Lines written to it go to the console's shell
    pub commands: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Paths::in_directory(home.join("workspace/celeste-wiiu/build/console"))
    }
}

impl Paths {
    pub fn in_directory(directory: PathBuf) -> Paths {
        Paths {
            syslog: directory.join("aroma.log"),
            program: directory.join("game.log"),
            commands: directory.join("commands.fifo"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// The console connects here with its syslog
    pub syslog: u16,
    /// The program's own log arrives here over UDP
    pub program: u16,
    /// The beacon that tells the console where to connect goes to this port of the console
    pub beacon: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Ports {
            syslog: 7965,
            program: 4405,
            beacon: 4445,
        }
    }
}
