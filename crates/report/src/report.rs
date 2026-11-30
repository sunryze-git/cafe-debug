/// What kind of failure the kernel reported
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Memory,
    Illegal,
    Abort,
    /// A crash of no known kind; `message` has the kernel's own words
    Exception,
    /// A fatal error without a thread context; `log` has the lines before it
    Fatal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub address: u32,
    /// Demangled, or the address when the frame has no name
    pub function: String,
    /// As the kernel printed it, empty when the frame has no name
    pub symbol: String,
    pub module: String,
    pub offset: Option<u32>,
    /// A system library, or a place no module owns
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub kind: Kind,
    /// The address the program touched (memory) or executed (illegal)
    pub address: u32,
    /// The abort's message, or the kernel's own wording for an exception
    pub message: String,
    pub program: String,
    pub core: u32,
    pub process: u32,
    /// `hh:mm:ss` since the console started
    pub uptime: String,
    /// MCP's count of fatal errors, once MCP has printed it
    pub crash_count: Option<u32>,
    pub registers: Option<[u32; 32]>,
    /// Where SRR0 points
    pub crash: Option<Frame>,
    /// The crash site first, then the stack trace; frames of address 0 are left out
    pub frames: Vec<Frame>,
    /// For reports without a thread context: the last lines before the fatal error
    pub log: Vec<String>,
}

const NULL_POINTER_RANGE: u32 = 0x10000;

/// Four bytes of letters, digits or punctuation: a string used as a pointer
fn text_pointer(value: u32) -> Option<String> {
    let bytes = value.to_be_bytes();
    bytes
        .iter()
        .all(|byte| (0x21..=0x7e).contains(byte))
        .then(|| bytes.iter().map(|&byte| char::from(byte)).collect())
}

fn memory_access(address: u32) -> String {
    let text = format!("Address {address:#010x}");

    if address < NULL_POINTER_RANGE {
        if address == 0 {
            return format!("{text} (null)");
        }

        return format!("{text} (null + {address:#x})");
    }

    match text_pointer(address) {
        Some(characters) => format!("{text} (\"{characters}\")"),
        None => text,
    }
}

impl Frame {
    /// `function +0x84`
    pub fn label(&self) -> String {
        match self.offset {
            Some(offset) => format!("{} +{offset:#x}", self.function),
            None => self.function.clone(),
        }
    }
}

impl Report {
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Memory => "Invalid memory access",
            Kind::Illegal => "Illegal instruction",
            Kind::Abort => "Abort",
            Kind::Exception => "Exception",
            Kind::Fatal => "Fatal error",
        }
    }

    /// What the program did, empty when there is nothing to say
    pub fn detail(&self) -> String {
        match self.kind {
            Kind::Memory => memory_access(self.address),
            Kind::Illegal => format!("Address {:#010x}", self.address),
            Kind::Abort | Kind::Exception | Kind::Fatal => self.message.clone(),
        }
    }

    /// Program, core and pid, uptime
    pub fn facts(&self) -> String {
        let mut facts = Vec::new();

        if !self.program.is_empty() {
            facts.push(self.program.clone());
        }

        if self.kind != Kind::Fatal {
            facts.push(format!("core {}, pid {}", self.core, self.process));
        }

        if !self.uptime.is_empty() {
            facts.push(format!("uptime {}", self.uptime));
        }

        facts.join(", ")
    }

    /// The index in `frames` of the first frame that belongs to the program
    pub fn first_program_frame(&self) -> Option<usize> {
        self.frames.iter().position(|frame| !frame.system)
    }

    /// The index in `frames` of where it happened: the crash site, or for an abort the first program
    /// frame below the system's own
    pub fn place_index(&self) -> Option<usize> {
        if self.crash.is_none() || self.kind == Kind::Fatal {
            return None;
        }

        match self.first_program_frame() {
            Some(index) if self.kind == Kind::Abort => Some(index),
            _ => Some(0),
        }
    }

    pub fn place(&self) -> Option<&Frame> {
        self.frames.get(self.place_index()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: Kind) -> Report {
        Report {
            kind,
            address: 0,
            message: String::new(),
            program: String::new(),
            core: 0,
            process: 0,
            uptime: String::new(),
            crash_count: None,
            registers: None,
            crash: None,
            frames: Vec::new(),
            log: Vec::new(),
        }
    }

    fn memory(address: u32) -> String {
        Report {
            address,
            ..report(Kind::Memory)
        }
        .detail()
    }

    #[test]
    fn titles() {
        assert_eq!(report(Kind::Memory).title(), "Invalid memory access");
        assert_eq!(report(Kind::Illegal).title(), "Illegal instruction");
        assert_eq!(report(Kind::Abort).title(), "Abort");
        assert_eq!(report(Kind::Exception).title(), "Exception");
        assert_eq!(report(Kind::Fatal).title(), "Fatal error");
    }

    #[test]
    fn memory_details() {
        assert_eq!(memory(0), "Address 0x00000000 (null)");
        assert_eq!(memory(0x3a4), "Address 0x000003a4 (null + 0x3a4)");
        assert_eq!(memory(0xffff), "Address 0x0000ffff (null + 0xffff)");
        assert_eq!(memory(0x1_0000), "Address 0x00010000");
        assert_eq!(memory(0x6974_6e3d), "Address 0x69746e3d (\"itn=\")");
        assert_eq!(memory(0x1052_ccb0), "Address 0x1052ccb0");
        assert_eq!(memory(0x4100_4142), "Address 0x41004142");
    }

    #[test]
    fn illegal_detail_is_the_address() {
        let illegal = Report {
            address: 0x0c00_0c18,
            ..report(Kind::Illegal)
        };
        assert_eq!(illegal.detail(), "Address 0x0c000c18");
    }

    #[test]
    fn abort_and_exception_detail_is_the_message() {
        for kind in [Kind::Abort, Kind::Exception] {
            let found = Report {
                message: "Abort called.".into(),
                ..report(kind)
            };

            assert_eq!(found.detail(), "Abort called.");
        }

        assert_eq!(report(Kind::Fatal).detail(), "");
    }

    #[test]
    fn facts() {
        let found = Report {
            core: 1,
            process: 15,
            uptime: "00:00:47".into(),
            ..report(Kind::Memory)
        };

        assert_eq!(found.facts(), "core 1, pid 15, uptime 00:00:47");
        let named = Report {
            program: "safe.rpx".into(),
            ..found
        };

        assert_eq!(named.facts(), "safe.rpx, core 1, pid 15, uptime 00:00:47");
    }

    #[test]
    fn facts_of_a_fatal_error_have_no_core() {
        let fatal = Report {
            core: 1,
            uptime: "00:00:47".into(),
            ..report(Kind::Fatal)
        };

        assert_eq!(fatal.facts(), "uptime 00:00:47");
        assert_eq!(report(Kind::Fatal).facts(), "");
    }

    #[test]
    fn frame_labels() {
        let frame = Frame {
            address: 0x0c00_0284,
            function: "main".into(),
            symbol: "main".into(),
            module: "safe".into(),
            offset: Some(0x198),
            system: false,
        };

        assert_eq!(frame.label(), "main +0x198");
        let unnamed = Frame {
            function: "0x00801d90".into(),
            offset: None,
            ..frame
        };

        assert_eq!(unnamed.label(), "0x00801d90");
    }
}
