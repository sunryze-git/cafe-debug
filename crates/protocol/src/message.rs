use std::fmt;

use crate::error::Error;
use crate::frame::Frame;

pub const MAX_READ: u32 = 0x10000;
/// A whole `WriteSd` frame stays within `MAX_PAYLOAD`, so older agents can still answer unknown type
pub const MAX_SD_WRITE: u32 = 0x8000;
/// One write request carries 4..=64 bytes, a multiple of 4
pub const MIN_WRITE: usize = 4;
pub const MAX_WRITE: usize = 64;
/// One thread scan covers at most 64 MiB and reports 1..=256 threads
pub const MAX_SCAN_SPAN: u32 = 0x0400_0000;
pub const MAX_SCAN_THREADS: u32 = 256;
/// The longest file name a request carries
pub const MAX_LOG_NAME: usize = 255;

pub mod kind {
    pub const HELLO: u8 = 0x01;
    pub const READ_MEMORY: u8 = 0x02;
    pub const CRASH_REPORT: u8 = 0x03;
    pub const RESTART: u8 = 0x04;
    pub const LIST_SYSTEM_LOGS: u8 = 0x05;
    pub const READ_SYSTEM_LOG: u8 = 0x06;
    pub const MEMORY_REGIONS: u8 = 0x07;
    pub const LED_STATUS: u8 = 0x08;
    pub const LIST_SD: u8 = 0x09;
    pub const READ_SD: u8 = 0x0a;
    pub const READ_BSP: u8 = 0x0b;
    pub const PULSE_LED: u8 = 0x0c;
    pub const BSP_LED_STATUS: u8 = 0x0d;
    pub const POWER_OFF: u8 = 0x0e;
    pub const CPU_TIMES: u8 = 0x0f;
    pub const RESTORE_LED: u8 = 0x10;
    pub const WRITE_MEMORY: u8 = 0x11;
    pub const FIND_THREADS: u8 = 0x12;
    pub const WRITE_SD: u8 = 0x13;
    pub const REMOVE_SD: u8 = 0x14;
    pub const RENAME_SD: u8 = 0x15;
    pub const MAKE_SD_DIRECTORY: u8 = 0x16;
    pub const DISPLAY_TRACE: u8 = 0x17;
    pub const RESET_DRH: u8 = 0x18;
    pub const SET_FAN_MODE: u8 = 0x19;
    pub const START_DRC_PAIRING: u8 = 0x1a;
    pub const STOP_DRC_PAIRING: u8 = 0x1b;
    pub const DRC_PAIRING_STATUS: u8 = 0x1c;
    pub const DRC_WLAN_SETTINGS: u8 = 0x1d;
    pub const HELLO_REPLY: u8 = 0x81;
    pub const READ_MEMORY_REPLY: u8 = 0x82;
    pub const CRASH_REPORT_REPLY: u8 = 0x83;
    pub const RESTART_REPLY: u8 = 0x84;
    pub const LIST_SYSTEM_LOGS_REPLY: u8 = 0x85;
    pub const READ_SYSTEM_LOG_REPLY: u8 = 0x86;
    pub const MEMORY_REGIONS_REPLY: u8 = 0x87;
    pub const LED_STATUS_REPLY: u8 = 0x88;
    pub const LIST_SD_REPLY: u8 = 0x89;
    pub const READ_SD_REPLY: u8 = 0x8a;
    pub const READ_BSP_REPLY: u8 = 0x8b;
    pub const PULSE_LED_REPLY: u8 = 0x8c;
    pub const BSP_LED_STATUS_REPLY: u8 = 0x8d;
    pub const POWERING_OFF_REPLY: u8 = 0x8e;
    pub const CPU_TIMES_REPLY: u8 = 0x8f;
    pub const RESTORE_LED_REPLY: u8 = 0x90;
    pub const WRITE_MEMORY_REPLY: u8 = 0x91;
    pub const FIND_THREADS_REPLY: u8 = 0x92;
    pub const WRITE_SD_REPLY: u8 = 0x93;
    pub const REMOVE_SD_REPLY: u8 = 0x94;
    pub const RENAME_SD_REPLY: u8 = 0x95;
    pub const MAKE_SD_DIRECTORY_REPLY: u8 = 0x96;
    pub const DISPLAY_TRACE_REPLY: u8 = 0x97;
    pub const RESET_DRH_REPLY: u8 = 0x98;
    pub const SET_FAN_MODE_REPLY: u8 = 0x99;
    pub const START_DRC_PAIRING_REPLY: u8 = 0x9a;
    pub const STOP_DRC_PAIRING_REPLY: u8 = 0x9b;
    pub const DRC_PAIRING_STATUS_REPLY: u8 = 0x9c;
    pub const DRC_WLAN_SETTINGS_REPLY: u8 = 0x9d;
    pub const CRASH: u8 = 0xC1;
    pub const ERROR: u8 = 0xFF;
}

const READ_STATUS_OK: u32 = 0;
const READ_STATUS_REFUSED: u32 = 1;
const WRITE_STATUS_WRITTEN: u32 = 0;
const WRITE_STATUS_REFUSED: u32 = 1;
const SCAN_STATUS_OK: u32 = 0;
const SCAN_STATUS_REFUSED: u32 = 1;
/// u32 status, u32 next, u32 count
const SCAN_HEADER: usize = 12;
const LOG_STATUS_OK: u32 = 0;
const LOG_STATUS_REFUSED: u32 = 1;
/// u32 offset, u32 length, u8 name length
const READ_LOG_HEADER: usize = 9;
/// u32 size, two 8-byte times, u8 name length
const LOG_FILE_HEADER: usize = 21;
const MEMORY_REGION_SIZE: usize = 12;
const LED_STATUS_SIZE: usize = 16;
pub const MAX_SD_PATH: usize = 255;
pub const SD_LIST_LIMIT: u16 = 16;
const SD_LIST_HEADER: usize = 7;
const SD_READ_HEADER: usize = 9;
/// u32 offset, u32 length, u8 path length
const SD_WRITE_HEADER: usize = 9;
const BSP_LED_STATUS_SIZE: usize = 24;
/// Registers per display controller in a trace record
pub const TRACE_REGISTERS: usize = 6;
pub const TRACE_RECORDS: usize = 64;
const TRACE_LINE: usize = 64;
/// u32 step, u32 ring offset, two heads of registers, the line
const TRACE_RECORD_SIZE: usize = 8 + 2 * TRACE_REGISTERS * 4 + TRACE_LINE;

pub const CPU_CORES: usize = 3;
/// u32 status, u64 idle ticks, u64 idle start time
const CPU_CORE_SIZE: usize = 20;

pub const BSP_LED_BLUE: u32 = 0x20;
pub const BSP_LED_RED: u32 = 0x08;
pub const BSP_LED_PURPLE: u32 = 0x28;
pub const BSP_LED_ORANGE: u32 = 0x02;
/// Blue, red and orange on (0x20, 0x08, 0x02) and blink (0x10, 0x04, 0x01) bits
pub const BSP_LED_MASK: u32 = 0x3f;

/// Modes of the BSP's `CCRH/Reset`, the GamePad radio host's (DRH) hardware reset line. The agent
/// refuses mode 2, which puts the DRH in firmware-update mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum DrhReset {
    /// Releases the reset line
    Release = 1,
    /// Holds the DRH in reset until `Release` or `Reset`
    Hold = 3,
    /// Resets the DRH and releases it, as the system does at startup
    Reset = 4,
}

impl DrhReset {
    pub fn mode(self) -> u32 {
        self as u32
    }
}

/// GamePad slots the console pairs: 0 is `CCR_CDC_DESTINATION_DRC0`, 1 is `DRC1`
pub const DRC_PAIR_SLOTS: u32 = 2;
/// The longest pairing window the agent opens, in seconds
pub const DRC_PAIR_MAX_SECONDS: u32 = 600;
/// u32 code, 6-byte MAC, 2 bytes of padding
const DRC_PAIR_CODE_SIZE: usize = 12;
/// status, the settings, 3 bytes of padding
const DRC_WLAN_SETTINGS_REPLY_SIZE: usize = 4 + DrcWlanSettings::SIZE + 3;

/// The sync code nn_ccr's `CCRSysGetPincode` derives from the DRH's MAC, which the console shows on
/// the TV after SYNC is pressed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrcPairCode {
    /// Four digits from 0 to 3 read as a decimal number, such as 2301
    pub code: u32,
    /// The DRH's MAC address
    pub mac: [u8; 6],
}

impl DrcPairCode {
    /// The symbols the TV shows for the digits 0 to 3
    pub const SYMBOLS: [&'static str; 4] = ["spade", "heart", "diamond", "club"];

    pub fn digits(&self) -> [u8; 4] {
        let code = self.code;
        [
            (code / 1000 % 10) as u8,
            (code / 100 % 10) as u8,
            (code / 10 % 10) as u8,
            (code % 10) as u8,
        ]
    }

    /// The symbols, or None when a digit is above 3
    pub fn symbols(&self) -> Option<[&'static str; 4]> {
        let digits = self.digits();
        if self.code > 9999 || digits.iter().any(|&digit| digit > 3) {
            return None;
        }
        Some(digits.map(|digit| Self::SYMBOLS[usize::from(digit)]))
    }

    /// The 8-digit WPS PIN the agent gives the DRH: the code followed by 5678
    pub fn wps_pin(&self) -> String {
        format!("{:04}5678", self.code)
    }

    fn to_bytes(self) -> [u8; DRC_PAIR_CODE_SIZE] {
        let mut bytes = [0; DRC_PAIR_CODE_SIZE];
        bytes[..4].copy_from_slice(&self.code.to_be_bytes());
        bytes[4..10].copy_from_slice(&self.mac);
        bytes
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        DrcPairCode {
            code: word(bytes),
            mac: bytes[4..10].try_into().unwrap(),
        }
    }
}

/// What the DRH reports about pairing
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrcPairingStatus {
    /// `CCRCDCWpsStatus`: 0 while no pairing window is open and 1 while one is (seen on a console);
    /// wut names 0 paired, 1 searching, 2 pairing
    pub wps: u32,
    /// `CCRCDCGetMultiDrc`: how many GamePads the DRH serves, 1 or 2
    pub drcs: u32,
    pub code: DrcPairCode,
}

/// `CCRCDCGetWlanSettings`: the DRH's copy of `slc:ccr.cdc.config.wlan_settings`, which IOS-PAD
/// sends it on every attach. Debug output leaves the network key out.
#[derive(Clone, PartialEq, Eq)]
pub struct DrcWlanSettings {
    pub bytes: [u8; DrcWlanSettings::SIZE],
}

impl DrcWlanSettings {
    pub const SIZE: usize = 113;
    const CHANNEL: usize = 11;
    const AUTHENTICATION_METHOD: usize = 13;
    const ENCRYPTION_METHOD: usize = 14;
    const NETWORK_NAME: usize = 15;
    const NETWORK_NAME_LENGTH: usize = 47;
    const NETWORK_KEY: usize = 48;
    const NETWORK_KEY_LENGTH: usize = 112;

    /// `channel_assignment`
    pub fn channel(&self) -> u8 {
        self.bytes[Self::CHANNEL]
    }

    pub fn authentication_method(&self) -> u8 {
        self.bytes[Self::AUTHENTICATION_METHOD]
    }

    pub fn encryption_method(&self) -> u8 {
        self.bytes[Self::ENCRYPTION_METHOD]
    }

    /// The SSID, or None when `network_name_length` is above 32
    pub fn network_name(&self) -> Option<&[u8]> {
        let length = usize::from(self.bytes[Self::NETWORK_NAME_LENGTH]);
        self.bytes[Self::NETWORK_NAME..Self::NETWORK_NAME_LENGTH].get(..length)
    }

    /// The WPA2 key, or None when `network_key_length` is above 64
    pub fn network_key(&self) -> Option<&[u8]> {
        let length = usize::from(self.bytes[Self::NETWORK_KEY_LENGTH]);
        self.bytes[Self::NETWORK_KEY..Self::NETWORK_KEY_LENGTH].get(..length)
    }
}

impl fmt::Debug for DrcWlanSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DrcWlanSettings")
            .field(
                "network_name",
                &self
                    .network_name()
                    .map(|name| name.escape_ascii().to_string()),
            )
            .field("channel", &self.channel())
            .field("network_key_length", &self.network_key().map(<[u8]>::len))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BspAttribute {
    BoardRevision = 1,
    AsicRevision = 2,
    DevicePresence = 3,
    PowerMode = 4,
    IopClock = 5,
    CpuUtil = 6,
    SmcRevision = 7,
    NotificationLed = 8,
    RtcRevision = 9,
    RtcCounter = 10,
    RtcLowBattery = 11,
    PpcSummary = 12,
    PpcCore0Properties = 13,
    PpcCore1Properties = 14,
    PpcCore2Properties = 15,
    OsVersion = 16,
    SystemClock = 17,
    FanMode = 18,
    FanPower = 19,
    PowerFailureState = 20,
    RtcSram = 21,
    SystemError = 22,
    DrhResetSupport = 23,
    WakeTimer = 24,
    WakeTimerEnabled = 25,
    WokeByTimer = 26,
    OffTimer = 27,
    OffTimerEnabled = 28,
    DdrCounters = 29,
}

impl BspAttribute {
    pub const ALL: [Self; 29] = [
        Self::BoardRevision,
        Self::AsicRevision,
        Self::DevicePresence,
        Self::PowerMode,
        Self::IopClock,
        Self::CpuUtil,
        Self::SmcRevision,
        Self::NotificationLed,
        Self::RtcRevision,
        Self::RtcCounter,
        Self::RtcLowBattery,
        Self::PpcSummary,
        Self::PpcCore0Properties,
        Self::PpcCore1Properties,
        Self::PpcCore2Properties,
        Self::OsVersion,
        Self::SystemClock,
        Self::FanMode,
        Self::FanPower,
        Self::PowerFailureState,
        Self::RtcSram,
        Self::SystemError,
        Self::DrhResetSupport,
        Self::WakeTimer,
        Self::WakeTimerEnabled,
        Self::WokeByTimer,
        Self::OffTimer,
        Self::OffTimerEnabled,
        Self::DdrCounters,
    ];

    pub const fn id(self) -> u32 {
        self as u32
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::BoardRevision => "board_revision",
            Self::AsicRevision => "asic_revision",
            Self::DevicePresence => "device_presence",
            Self::PowerMode => "power_mode",
            Self::IopClock => "iop_clock",
            Self::CpuUtil => "cpu_util",
            Self::SmcRevision => "smc_revision",
            Self::NotificationLed => "notification_led",
            Self::RtcRevision => "rtc_revision",
            Self::RtcCounter => "rtc_counter",
            Self::RtcLowBattery => "rtc_low_battery",
            Self::PpcSummary => "ppc_summary",
            Self::PpcCore0Properties => "ppc_core0_properties",
            Self::PpcCore1Properties => "ppc_core1_properties",
            Self::PpcCore2Properties => "ppc_core2_properties",
            Self::OsVersion => "os_version",
            Self::SystemClock => "system_clock",
            Self::FanMode => "fan_mode",
            Self::FanPower => "fan_power",
            Self::PowerFailureState => "power_failure_state",
            Self::RtcSram => "rtc_sram",
            Self::SystemError => "system_error",
            Self::DrhResetSupport => "drh_reset_support",
            Self::WakeTimer => "wake_timer",
            Self::WakeTimerEnabled => "wake_timer_enabled",
            Self::WokeByTimer => "woke_by_timer",
            Self::OffTimer => "off_timer",
            Self::OffTimerEnabled => "off_timer_enabled",
            Self::DdrCounters => "ddr_counters",
        }
    }

    pub const fn entity(self) -> &'static str {
        match self {
            Self::BoardRevision => "Sys/BoardRevision",
            Self::AsicRevision => "Sys/ASICRevision",
            Self::DevicePresence => "Sys/devicePresence",
            Self::PowerMode => "Sys/powerMode",
            Self::IopClock => "Sys/iopClock",
            Self::CpuUtil => "Sys/cpuUtil",
            Self::SmcRevision => "SMC/ProgramRevision",
            Self::NotificationLed => "SMC/NotificationLED",
            Self::RtcRevision => "RTC/RTC_REVISION",
            Self::RtcCounter => "RTC/RTC_COUNTER",
            Self::RtcLowBattery => "RTC/LOW_BATT",
            Self::PpcSummary => "PPC[0]/Summary",
            Self::PpcCore0Properties => "PPC[0]/CoreProperties",
            Self::PpcCore1Properties => "PPC[1]/CoreProperties",
            Self::PpcCore2Properties => "PPC[2]/CoreProperties",
            Self::OsVersion => "Sys/osVer",
            Self::SystemClock => "Sys/ClockInfo",
            Self::FanMode => "GPIO/FanSpeed",
            Self::FanPower => "GPIO/FanPower",
            Self::PowerFailureState => "SMC/PowerFailureState",
            Self::RtcSram => "RTC/RTC_SRAM",
            Self::SystemError => "SMC/SystemError",
            Self::DrhResetSupport => "CCRH/Summary",
            Self::WakeTimer => "RTC/ONTMR_SET",
            Self::WakeTimerEnabled => "RTC/ONTMR_EN",
            Self::WokeByTimer => "RTC/PONTMR_DTCT",
            Self::OffTimer => "RTC/OFFTMR_SET",
            Self::OffTimerEnabled => "RTC/OFFTMR_EN",
            Self::DdrCounters => "ddrperf/ctr_val",
        }
    }

    pub const fn size(self) -> usize {
        match self {
            Self::BoardRevision => 2,
            Self::AsicRevision => 8,
            Self::DevicePresence
            | Self::PowerMode
            | Self::CpuUtil
            | Self::RtcRevision
            | Self::RtcCounter
            | Self::RtcLowBattery
            | Self::DrhResetSupport
            | Self::WakeTimer
            | Self::WakeTimerEnabled
            | Self::WokeByTimer
            | Self::OffTimer
            | Self::OffTimerEnabled => 4,
            Self::IopClock => 8,
            Self::SmcRevision | Self::NotificationLed | Self::PowerFailureState => 1,
            Self::PpcSummary => 16,
            Self::PpcCore0Properties | Self::PpcCore1Properties | Self::PpcCore2Properties => 21,
            Self::OsVersion => 148,
            Self::SystemClock => 8,
            Self::FanMode | Self::FanPower => 4,
            Self::RtcSram | Self::DdrCounters => 64,
            Self::SystemError => 8,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|attribute| {
            attribute.name() == name || attribute.entity().eq_ignore_ascii_case(name)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BspLedState {
    Idle,
    Queued,
    Active,
    Restored,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BspLedStatus {
    pub ticket: u32,
    pub state: BspLedState,
    pub error: i32,
    pub color: u32,
    pub original: u32,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedState {
    Waiting,
    Starting,
    Alternating,
    Failed,
    /// `crash_led` is off in the agent's `agent.cfg`
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedStatus {
    pub state: LedState,
    pub last_error: i32,
    pub transitions: u32,
    pub value: u8,
}

/// Why a core's idle time could not be read
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuStatus {
    Ok,
    /// The idle contexts were not found in the application's memory
    NotFound,
    /// The idle context lies outside the readable memory
    Unreadable,
    /// The memory there is not an idle context
    BadTag,
    /// The kernel kept changing the times while they were read
    Unstable,
}

impl CpuStatus {
    fn from_u32(status: u32) -> Option<Self> {
        Some(match status {
            0 => Self::Ok,
            1 => Self::NotFound,
            2 => Self::Unreadable,
            3 => Self::BadTag,
            4 => Self::Unstable,
            _ => return None,
        })
    }
}

/// One PowerPC core's idle time, in timebase ticks (the console's 62,156,250 Hz clock)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuCoreTime {
    pub status: CpuStatus,
    /// Idle time of finished idle periods; zero unless `status` is `Ok`
    pub idle_ticks: u64,
    /// When the current idle period began, or 0 while the core is not idle
    pub idle_started: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMethod {
    KernelRead32,
    McpLoads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRegion {
    pub start: u32,
    pub end_exclusive: u32,
    pub method: ReadMethod,
}

/// The display controllers after a change during a title switch (`docs/protocol.md`, "Display trace")
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceRecord {
    /// 5 ms steps since the switch's first line
    pub step: u32,
    pub ring_offset: u32,
    /// TV, then GamePad: GRPH enable, control, swap control, primary surface address, pitch, and
    /// X end << 16 | Y end
    pub heads: [[u32; TRACE_REGISTERS]; 2],
    /// The syslog line written before the change
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayTrace {
    /// Odd while the agent records; the two differ when a trace started while this one was sent
    pub revision_before: u32,
    pub revision_after: u32,
    pub records: Vec<TraceRecord>,
}

/// What the PC asks of the agent
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello,
    ReadMemory {
        address: u32,
        length: u32,
    },
    CrashReport,
    Restart,
    PowerOff,
    ListSystemLogs,
    /// Bytes of a file in the console's log archive; `name` is at most 255 bytes
    ReadSystemLog {
        offset: u32,
        length: u32,
        name: String,
    },
    MemoryRegions,
    LedStatus,
    ListSd {
        path: String,
        offset: u32,
    },
    ReadSd {
        path: String,
        offset: u32,
        length: u32,
    },
    ReadBsp {
        id: u32,
    },
    /// `duration_ms` 0 holds the color until `RestoreLed`
    PulseLed {
        color: u32,
        duration_ms: u32,
    },
    RestoreLed {
        ticket: u32,
    },
    BspLedStatus,
    /// A `DrhReset` mode; the agent refuses other values
    ResetDrh {
        mode: u32,
    },
    /// Writes `GPIO/FanSpeed`; the agent refuses values other than 0 and 1
    SetFanMode {
        mode: u32,
    },
    /// Opens the DRH's WPS registrar for a GamePad slot (below `DRC_PAIR_SLOTS`) for 1 to
    /// `DRC_PAIR_MAX_SECONDS` seconds
    StartDrcPairing {
        slot: u32,
        seconds: u32,
    },
    StopDrcPairing,
    DrcPairingStatus,
    DrcWlanSettings,
    CpuTimes,
    /// Whole words into the PowerPC application area, at most `MAX_WRITE` bytes
    WriteMemory {
        address: u32,
        bytes: Vec<u8>,
    },
    /// Looks for OSThread tags in `[start, end)`; reports at most `max` threads
    FindThreads {
        start: u32,
        end: u32,
        max: u32,
    },
    /// At most `MAX_SD_WRITE` bytes below `/vol/external01`. Offset 0 creates or truncates the file;
    /// a later offset must equal the file's size
    WriteSd {
        path: String,
        offset: u32,
        data: Vec<u8>,
    },
    /// A file or an empty folder below `/vol/external01`
    RemoveSd {
        path: String,
    },
    RenameSd {
        from: String,
        to: String,
    },
    MakeSdDirectory {
        path: String,
    },
    /// Arms a trace of the next title switch, or reads the last trace
    DisplayTrace {
        arm: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdEntry {
    pub name: String,
    pub size: u32,
    pub directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdList {
    Entries {
        next_offset: Option<u32>,
        entries: Vec<SdEntry>,
    },
    Failed(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdRead {
    Data { size: u32, bytes: Vec<u8> },
    Refused,
    Failed(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdWrite {
    /// The file's size after the write
    Written {
        size: u32,
    },
    Refused,
    /// The file system's status
    Failed(u32),
}

/// The outcome of a request that changes the SD card without returning data
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdStatus {
    Done,
    Refused,
    /// The file system's status
    Failed(u32),
}

/// A file of the console's log archive, with the time words of its directory entry as they are
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub name: String,
    pub size: u32,
    pub created: u64,
    pub modified: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogList {
    Files(Vec<LogFile>),
    /// The file system's status
    Failed(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogRead {
    /// Shorter than asked at the end of the file
    Data(Vec<u8>),
    /// The agent does not read a file of that name
    Refused,
    /// The file system's status
    Failed(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    UnknownType,
    BadLength,
    BadHeader,
    Other(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryRead {
    Data(Vec<u8>),
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteResult {
    /// The bytes read back after the write
    Written(Vec<u8>),
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadScan {
    Found {
        /// Where the scan stopped: the end of the range, or the first address not yet scanned
        next: u32,
        /// OSThread physical addresses in ascending order
        threads: Vec<u32>,
    },
    Refused,
}

/// What the agent sends: replies, and the events it sends on its own
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Hello {
        version: u16,
        name: String,
    },
    ReadMemory(MemoryRead),
    CrashReport {
        number: u32,
        text: String,
    },
    Restarting,
    PoweringOff,
    SystemLogs(LogList),
    SystemLog(LogRead),
    MemoryRegions(Vec<MemoryRegion>),
    LedStatus(LedStatus),
    SdList(SdList),
    SdRead(SdRead),
    SdWrite(SdWrite),
    SdRemove(SdStatus),
    SdRename(SdStatus),
    SdMakeDirectory(SdStatus),
    BspRead {
        status: i32,
        bytes: Vec<u8>,
    },
    LedPulse {
        status: i32,
        ticket: u32,
    },
    LedRestore {
        status: i32,
    },
    DrhReset {
        status: i32,
    },
    FanMode {
        status: i32,
    },
    /// The code is set whenever the DRH's MAC was read, even if the pairing window did not open
    DrcPairingStarted {
        status: i32,
        code: DrcPairCode,
    },
    DrcPairingStopped {
        status: i32,
    },
    /// The status is all zero unless `status` is 0
    DrcPairingStatus {
        status: i32,
        pairing: DrcPairingStatus,
    },
    /// The settings are all zero unless `status` is 0
    DrcWlanSettings {
        status: i32,
        settings: DrcWlanSettings,
    },
    BspLedStatus(BspLedStatus),
    CpuTimes([CpuCoreTime; CPU_CORES]),
    WriteMemory(WriteResult),
    FindThreads(ThreadScan),
    DisplayTrace(DisplayTrace),
    Crash {
        number: u32,
    },
    Error(ErrorCode),
}

impl ErrorCode {
    pub fn from_u32(code: u32) -> Self {
        match code {
            1 => ErrorCode::UnknownType,
            2 => ErrorCode::BadLength,
            3 => ErrorCode::BadHeader,
            other => ErrorCode::Other(other),
        }
    }

    pub fn to_u32(self) -> u32 {
        match self {
            ErrorCode::UnknownType => 1,
            ErrorCode::BadLength => 2,
            ErrorCode::BadHeader => 3,
            ErrorCode::Other(code) => code,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorCode::UnknownType => write!(f, "unknown request type"),
            ErrorCode::BadLength => write!(f, "bad length"),
            ErrorCode::BadHeader => write!(f, "bad magic or version"),
            ErrorCode::Other(code) => write!(f, "code {code}"),
        }
    }
}

fn bad_payload(frame: &Frame) -> Error {
    Error::BadPayload {
        kind: frame.kind,
        length: frame.payload.len(),
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn push_path(payload: &mut Vec<u8>, path: &str) {
    let path = &path.as_bytes()[..path.len().min(MAX_SD_PATH)];
    payload.push(path.len() as u8);
    payload.extend_from_slice(path);
}

/// Splits a length-prefixed path off the front of `bytes`
fn split_path(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let (&length, rest) = bytes.split_first()?;
    let (path, rest) = rest.split_at_checked(usize::from(length))?;
    Some((std::str::from_utf8(path).ok()?, rest))
}

/// A payload that is one path and nothing else
fn single_path(frame: &Frame) -> Result<String, Error> {
    match split_path(&frame.payload) {
        Some((path, [])) => Ok(path.to_owned()),
        _ => Err(bad_payload(frame)),
    }
}

fn sd_status_payload(status: SdStatus) -> Vec<u8> {
    match status {
        SdStatus::Done => LOG_STATUS_OK,
        SdStatus::Refused => LOG_STATUS_REFUSED,
        SdStatus::Failed(status) => status,
    }
    .to_be_bytes()
    .to_vec()
}

fn sd_status(payload: &[u8]) -> SdStatus {
    match word(payload) {
        LOG_STATUS_OK => SdStatus::Done,
        LOG_STATUS_REFUSED => SdStatus::Refused,
        status => SdStatus::Failed(status),
    }
}

fn encode_log_files(files: &[LogFile]) -> Vec<u8> {
    let mut payload = LOG_STATUS_OK.to_be_bytes().to_vec();
    payload.extend_from_slice(&(files.len() as u32).to_be_bytes());

    for file in files {
        let name = &file.name.as_bytes()[..file.name.len().min(MAX_LOG_NAME)];
        payload.extend_from_slice(&file.size.to_be_bytes());
        payload.extend_from_slice(&file.created.to_be_bytes());
        payload.extend_from_slice(&file.modified.to_be_bytes());
        payload.push(name.len() as u8);
        payload.extend_from_slice(name);
    }

    payload
}

/// `None` when the entries do not fill the payload exactly
fn decode_log_list(payload: &[u8]) -> Option<Message> {
    let status = word(payload);
    let count = word(&payload[4..]) as usize;
    let mut rest = &payload[8..];

    if status != LOG_STATUS_OK {
        return (count == 0 && rest.is_empty())
            .then_some(Message::SystemLogs(LogList::Failed(status)));
    }

    let mut files = Vec::new();

    for _ in 0..count {
        if rest.len() < LOG_FILE_HEADER {
            return None;
        }

        let name_length = usize::from(rest[LOG_FILE_HEADER - 1]);
        let entry_length = LOG_FILE_HEADER + name_length;
        if rest.len() < entry_length {
            return None;
        }

        files.push(LogFile {
            size: word(rest),
            created: u64::from_be_bytes(rest[4..12].try_into().ok()?),
            modified: u64::from_be_bytes(rest[12..20].try_into().ok()?),
            name: String::from_utf8_lossy(&rest[LOG_FILE_HEADER..entry_length]).into_owned(),
        });

        rest = &rest[entry_length..];
    }

    rest.is_empty()
        .then_some(Message::SystemLogs(LogList::Files(files)))
}

fn encode_display_trace(trace: &DisplayTrace) -> Vec<u8> {
    let mut payload = trace.revision_before.to_be_bytes().to_vec();
    payload.extend_from_slice(&(trace.records.len() as u32).to_be_bytes());
    for record in &trace.records {
        payload.extend_from_slice(&record.step.to_be_bytes());
        payload.extend_from_slice(&record.ring_offset.to_be_bytes());
        for value in record.heads.iter().flatten() {
            payload.extend_from_slice(&value.to_be_bytes());
        }
        let mut line = [0u8; TRACE_LINE];
        let text = &record.line.as_bytes()[..record.line.len().min(TRACE_LINE - 1)];
        line[..text.len()].copy_from_slice(text);
        payload.extend_from_slice(&line);
    }
    payload.extend_from_slice(&trace.revision_after.to_be_bytes());
    payload
}

fn decode_display_trace(payload: &[u8]) -> Option<DisplayTrace> {
    if payload.len() < 12 {
        return None;
    }
    let count = word(&payload[4..]) as usize;
    if count > TRACE_RECORDS || payload.len() != 12 + count * TRACE_RECORD_SIZE {
        return None;
    }
    let records = payload[8..8 + count * TRACE_RECORD_SIZE]
        .as_chunks::<TRACE_RECORD_SIZE>()
        .0
        .iter()
        .map(|bytes| {
            let mut heads = [[0u32; TRACE_REGISTERS]; 2];
            for (i, value) in heads.iter_mut().flatten().enumerate() {
                *value = word(&bytes[8 + 4 * i..]);
            }
            let line = &bytes[TRACE_RECORD_SIZE - TRACE_LINE..];
            let end = line.iter().position(|&b| b == 0).unwrap_or(TRACE_LINE);
            TraceRecord {
                step: word(bytes),
                ring_offset: word(&bytes[4..]),
                heads,
                line: String::from_utf8_lossy(&line[..end]).into_owned(),
            }
        })
        .collect();
    Some(DisplayTrace {
        revision_before: word(payload),
        revision_after: word(&payload[payload.len() - 4..]),
        records,
    })
}

fn encode_memory_regions(regions: &[MemoryRegion]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + regions.len() * MEMORY_REGION_SIZE);
    payload.extend_from_slice(&(regions.len() as u32).to_be_bytes());

    for region in regions {
        payload.extend_from_slice(&region.start.to_be_bytes());
        payload.extend_from_slice(&region.end_exclusive.to_be_bytes());
        payload.extend_from_slice(
            &(match region.method {
                ReadMethod::KernelRead32 => 0u32,
                ReadMethod::McpLoads => 1u32,
            })
            .to_be_bytes(),
        );
    }

    payload
}

fn decode_memory_regions(payload: &[u8]) -> Option<Vec<MemoryRegion>> {
    if payload.len() < 4 {
        return None;
    }

    let count = word(payload) as usize;
    let expected = 4usize.checked_add(count.checked_mul(MEMORY_REGION_SIZE)?)?;
    if payload.len() != expected {
        return None;
    }

    let mut regions = Vec::with_capacity(count);

    for entry in payload[4..].as_chunks::<MEMORY_REGION_SIZE>().0 {
        let start = word(entry);
        let end_exclusive = word(&entry[4..]);
        if end_exclusive <= start {
            return None;
        }

        let method = match word(&entry[8..]) {
            0 => ReadMethod::KernelRead32,
            1 => ReadMethod::McpLoads,
            _ => return None,
        };

        regions.push(MemoryRegion {
            start,
            end_exclusive,
            method,
        });
    }

    Some(regions)
}

impl Request {
    pub fn to_frame(&self) -> Frame {
        match self {
            Request::Hello => Frame::new(kind::HELLO, Vec::new()),
            Request::ReadMemory { address, length } => {
                let mut payload = address.to_be_bytes().to_vec();
                payload.extend_from_slice(&length.to_be_bytes());
                Frame::new(kind::READ_MEMORY, payload)
            }
            Request::CrashReport => Frame::new(kind::CRASH_REPORT, Vec::new()),
            Request::Restart => Frame::new(kind::RESTART, Vec::new()),
            Request::PowerOff => Frame::new(kind::POWER_OFF, Vec::new()),
            Request::ListSystemLogs => Frame::new(kind::LIST_SYSTEM_LOGS, Vec::new()),
            Request::ReadSystemLog {
                offset,
                length,
                name,
            } => {
                let name = &name.as_bytes()[..name.len().min(MAX_LOG_NAME)];
                let mut payload = offset.to_be_bytes().to_vec();
                payload.extend_from_slice(&length.to_be_bytes());
                payload.push(name.len() as u8);
                payload.extend_from_slice(name);
                Frame::new(kind::READ_SYSTEM_LOG, payload)
            }
            Request::MemoryRegions => Frame::new(kind::MEMORY_REGIONS, Vec::new()),
            Request::LedStatus => Frame::new(kind::LED_STATUS, Vec::new()),
            Request::ListSd { path, offset } => {
                let mut payload = offset.to_be_bytes().to_vec();
                payload.extend_from_slice(&SD_LIST_LIMIT.to_be_bytes());
                payload.push(path.len().min(MAX_SD_PATH) as u8);
                payload.extend_from_slice(&path.as_bytes()[..path.len().min(MAX_SD_PATH)]);
                Frame::new(kind::LIST_SD, payload)
            }
            Request::ReadSd {
                path,
                offset,
                length,
            } => {
                let mut payload = offset.to_be_bytes().to_vec();
                payload.extend_from_slice(&length.to_be_bytes());
                payload.push(path.len().min(MAX_SD_PATH) as u8);
                payload.extend_from_slice(&path.as_bytes()[..path.len().min(MAX_SD_PATH)]);
                Frame::new(kind::READ_SD, payload)
            }
            Request::ReadBsp { id } => Frame::new(kind::READ_BSP, id.to_be_bytes().to_vec()),
            Request::PulseLed { color, duration_ms } => {
                let mut payload = color.to_be_bytes().to_vec();
                payload.extend_from_slice(&duration_ms.to_be_bytes());
                Frame::new(kind::PULSE_LED, payload)
            }
            Request::RestoreLed { ticket } => {
                Frame::new(kind::RESTORE_LED, ticket.to_be_bytes().to_vec())
            }
            Request::BspLedStatus => Frame::new(kind::BSP_LED_STATUS, Vec::new()),
            Request::ResetDrh { mode } => Frame::new(kind::RESET_DRH, mode.to_be_bytes().to_vec()),
            Request::SetFanMode { mode } => {
                Frame::new(kind::SET_FAN_MODE, mode.to_be_bytes().to_vec())
            }
            Request::StartDrcPairing { slot, seconds } => {
                let mut payload = slot.to_be_bytes().to_vec();
                payload.extend_from_slice(&seconds.to_be_bytes());
                Frame::new(kind::START_DRC_PAIRING, payload)
            }
            Request::StopDrcPairing => Frame::new(kind::STOP_DRC_PAIRING, Vec::new()),
            Request::DrcPairingStatus => Frame::new(kind::DRC_PAIRING_STATUS, Vec::new()),
            Request::DrcWlanSettings => Frame::new(kind::DRC_WLAN_SETTINGS, Vec::new()),
            Request::CpuTimes => Frame::new(kind::CPU_TIMES, Vec::new()),
            Request::WriteMemory { address, bytes } => {
                let mut payload = address.to_be_bytes().to_vec();
                payload.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                payload.extend_from_slice(bytes);
                Frame::new(kind::WRITE_MEMORY, payload)
            }
            Request::DisplayTrace { arm } => {
                Frame::new(kind::DISPLAY_TRACE, u32::from(*arm).to_be_bytes().to_vec())
            }
            Request::FindThreads { start, end, max } => {
                let mut payload = start.to_be_bytes().to_vec();
                payload.extend_from_slice(&end.to_be_bytes());
                payload.extend_from_slice(&max.to_be_bytes());
                Frame::new(kind::FIND_THREADS, payload)
            }
            Request::WriteSd { path, offset, data } => {
                let mut payload = offset.to_be_bytes().to_vec();
                payload.extend_from_slice(&(data.len() as u32).to_be_bytes());
                push_path(&mut payload, path);
                payload.extend_from_slice(data);
                Frame::new(kind::WRITE_SD, payload)
            }
            Request::RemoveSd { path } => {
                let mut payload = Vec::new();
                push_path(&mut payload, path);
                Frame::new(kind::REMOVE_SD, payload)
            }
            Request::RenameSd { from, to } => {
                let mut payload = Vec::new();
                push_path(&mut payload, from);
                push_path(&mut payload, to);
                Frame::new(kind::RENAME_SD, payload)
            }
            Request::MakeSdDirectory { path } => {
                let mut payload = Vec::new();
                push_path(&mut payload, path);
                Frame::new(kind::MAKE_SD_DIRECTORY, payload)
            }
        }
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, Error> {
        let length = frame.payload.len();
        match (frame.kind, length) {
            (kind::HELLO, 0) => Ok(Request::Hello),
            (kind::READ_MEMORY, 8) => Ok(Request::ReadMemory {
                address: word(&frame.payload),
                length: word(&frame.payload[4..]),
            }),
            (kind::CRASH_REPORT, 0) => Ok(Request::CrashReport),
            (kind::RESTART, 0) => Ok(Request::Restart),
            (kind::POWER_OFF, 0) => Ok(Request::PowerOff),
            (kind::LIST_SYSTEM_LOGS, 0) => Ok(Request::ListSystemLogs),
            (kind::READ_SYSTEM_LOG, length)
                if length >= READ_LOG_HEADER
                    && length
                        == READ_LOG_HEADER + usize::from(frame.payload[READ_LOG_HEADER - 1]) =>
            {
                Ok(Request::ReadSystemLog {
                    offset: word(&frame.payload),
                    length: word(&frame.payload[4..]),
                    name: String::from_utf8_lossy(&frame.payload[READ_LOG_HEADER..]).into_owned(),
                })
            }
            (kind::MEMORY_REGIONS, 0) => Ok(Request::MemoryRegions),
            (kind::LED_STATUS, 0) => Ok(Request::LedStatus),
            (kind::LIST_SD, length)
                if length >= SD_LIST_HEADER
                    && length == SD_LIST_HEADER + usize::from(frame.payload[6])
                    && u16::from_be_bytes([frame.payload[4], frame.payload[5]])
                        == SD_LIST_LIMIT =>
            {
                let path = std::str::from_utf8(&frame.payload[SD_LIST_HEADER..])
                    .map_err(|_| bad_payload(frame))?
                    .to_owned();
                Ok(Request::ListSd {
                    path,
                    offset: word(&frame.payload),
                })
            }
            (kind::READ_SD, length)
                if length >= SD_READ_HEADER
                    && length == SD_READ_HEADER + usize::from(frame.payload[8]) =>
            {
                let path = std::str::from_utf8(&frame.payload[SD_READ_HEADER..])
                    .map_err(|_| bad_payload(frame))?
                    .to_owned();
                Ok(Request::ReadSd {
                    path,
                    offset: word(&frame.payload),
                    length: word(&frame.payload[4..]),
                })
            }
            (kind::READ_BSP, 4) => Ok(Request::ReadBsp {
                id: word(&frame.payload),
            }),
            (kind::PULSE_LED, 8) => Ok(Request::PulseLed {
                color: word(&frame.payload),
                duration_ms: word(&frame.payload[4..]),
            }),
            (kind::RESTORE_LED, 4) => Ok(Request::RestoreLed {
                ticket: word(&frame.payload),
            }),
            (kind::BSP_LED_STATUS, 0) => Ok(Request::BspLedStatus),
            (kind::RESET_DRH, 4) => Ok(Request::ResetDrh {
                mode: word(&frame.payload),
            }),
            (kind::SET_FAN_MODE, 4) => Ok(Request::SetFanMode {
                mode: word(&frame.payload),
            }),
            (kind::START_DRC_PAIRING, 8) => Ok(Request::StartDrcPairing {
                slot: word(&frame.payload),
                seconds: word(&frame.payload[4..]),
            }),
            (kind::STOP_DRC_PAIRING, 0) => Ok(Request::StopDrcPairing),
            (kind::DRC_PAIRING_STATUS, 0) => Ok(Request::DrcPairingStatus),
            (kind::DRC_WLAN_SETTINGS, 0) => Ok(Request::DrcWlanSettings),
            (kind::CPU_TIMES, 0) => Ok(Request::CpuTimes),
            (kind::WRITE_MEMORY, length)
                if length >= 8 && word(&frame.payload[4..]) as usize == length - 8 =>
            {
                Ok(Request::WriteMemory {
                    address: word(&frame.payload),
                    bytes: frame.payload[8..].to_vec(),
                })
            }
            (kind::DISPLAY_TRACE, 4) => Ok(Request::DisplayTrace {
                arm: word(&frame.payload) != 0,
            }),
            (kind::FIND_THREADS, 12) => Ok(Request::FindThreads {
                start: word(&frame.payload),
                end: word(&frame.payload[4..]),
                max: word(&frame.payload[8..]),
            }),
            (kind::WRITE_SD, length) if length >= SD_WRITE_HEADER => {
                let (path, data) =
                    split_path(&frame.payload[8..]).ok_or_else(|| bad_payload(frame))?;
                if word(&frame.payload[4..]) > MAX_SD_WRITE
                    || data.len() != word(&frame.payload[4..]) as usize
                {
                    return Err(bad_payload(frame));
                }
                Ok(Request::WriteSd {
                    path: path.to_owned(),
                    offset: word(&frame.payload),
                    data: data.to_vec(),
                })
            }
            (kind::REMOVE_SD, _) => Ok(Request::RemoveSd {
                path: single_path(frame)?,
            }),
            (kind::RENAME_SD, _) => match split_path(&frame.payload)
                .and_then(|(from, rest)| Some((from, split_path(rest)?)))
            {
                Some((from, (to, []))) => Ok(Request::RenameSd {
                    from: from.to_owned(),
                    to: to.to_owned(),
                }),
                _ => Err(bad_payload(frame)),
            },
            (kind::MAKE_SD_DIRECTORY, _) => Ok(Request::MakeSdDirectory {
                path: single_path(frame)?,
            }),
            (
                kind::HELLO
                | kind::READ_MEMORY
                | kind::CRASH_REPORT
                | kind::RESTART
                | kind::LIST_SYSTEM_LOGS
                | kind::READ_SYSTEM_LOG
                | kind::MEMORY_REGIONS
                | kind::LED_STATUS
                | kind::POWER_OFF
                | kind::CPU_TIMES
                | kind::WRITE_MEMORY
                | kind::FIND_THREADS
                | kind::DISPLAY_TRACE,
                _,
            ) => Err(bad_payload(frame)),
            (kind::LIST_SD | kind::READ_SD | kind::WRITE_SD, _) => Err(bad_payload(frame)),
            (
                kind::READ_BSP
                | kind::PULSE_LED
                | kind::RESTORE_LED
                | kind::BSP_LED_STATUS
                | kind::RESET_DRH
                | kind::SET_FAN_MODE
                | kind::START_DRC_PAIRING
                | kind::STOP_DRC_PAIRING
                | kind::DRC_PAIRING_STATUS
                | kind::DRC_WLAN_SETTINGS,
                _,
            ) => Err(bad_payload(frame)),
            (other, _) => Err(Error::UnknownType(other)),
        }
    }
}

impl Message {
    pub fn to_frame(&self) -> Frame {
        match self {
            Message::Hello { version, name } => {
                let mut payload = version.to_be_bytes().to_vec();
                payload.extend_from_slice(&[0, 0]);
                payload.extend_from_slice(name.as_bytes());
                Frame::new(kind::HELLO_REPLY, payload)
            }
            Message::ReadMemory(MemoryRead::Data(bytes)) => {
                let mut payload = READ_STATUS_OK.to_be_bytes().to_vec();
                payload.extend_from_slice(bytes);
                Frame::new(kind::READ_MEMORY_REPLY, payload)
            }
            Message::ReadMemory(MemoryRead::Refused) => Frame::new(
                kind::READ_MEMORY_REPLY,
                READ_STATUS_REFUSED.to_be_bytes().to_vec(),
            ),
            Message::CrashReport { number, text } => {
                let mut payload = number.to_be_bytes().to_vec();
                payload.extend_from_slice(text.as_bytes());
                Frame::new(kind::CRASH_REPORT_REPLY, payload)
            }
            Message::Restarting => Frame::new(kind::RESTART_REPLY, Vec::new()),
            Message::PoweringOff => Frame::new(kind::POWERING_OFF_REPLY, Vec::new()),
            Message::SystemLogs(list) => Frame::new(
                kind::LIST_SYSTEM_LOGS_REPLY,
                match list {
                    LogList::Files(files) => encode_log_files(files),
                    LogList::Failed(status) => {
                        let mut payload = status.to_be_bytes().to_vec();
                        payload.extend_from_slice(&0u32.to_be_bytes());
                        payload
                    }
                },
            ),
            Message::SystemLog(read) => {
                let (status, bytes): (u32, &[u8]) = match read {
                    LogRead::Data(bytes) => (LOG_STATUS_OK, bytes),
                    LogRead::Refused => (LOG_STATUS_REFUSED, &[]),
                    LogRead::Failed(status) => (*status, &[]),
                };

                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(bytes);
                Frame::new(kind::READ_SYSTEM_LOG_REPLY, payload)
            }
            Message::MemoryRegions(regions) => {
                Frame::new(kind::MEMORY_REGIONS_REPLY, encode_memory_regions(regions))
            }
            Message::LedStatus(status) => {
                let mut payload = match status.state {
                    LedState::Waiting => 0u32,
                    LedState::Starting => 1,
                    LedState::Alternating => 2,
                    LedState::Failed => 3,
                    LedState::Disabled => 4,
                }
                .to_be_bytes()
                .to_vec();
                payload.extend_from_slice(&status.last_error.to_be_bytes());
                payload.extend_from_slice(&status.transitions.to_be_bytes());
                payload.extend_from_slice(&u32::from(status.value).to_be_bytes());
                Frame::new(kind::LED_STATUS_REPLY, payload)
            }
            Message::SdList(SdList::Entries {
                next_offset,
                entries,
            }) => {
                let mut payload = Vec::new();
                payload.extend_from_slice(&LOG_STATUS_OK.to_be_bytes());
                payload.extend_from_slice(&next_offset.unwrap_or(u32::MAX).to_be_bytes());
                payload.extend_from_slice(&(entries.len() as u32).to_be_bytes());

                for entry in entries {
                    let name = entry.name.as_bytes();
                    payload.extend_from_slice(&entry.size.to_be_bytes());
                    payload.extend_from_slice(&(entry.directory as u32).to_be_bytes());
                    payload.push(name.len().min(MAX_SD_PATH) as u8);
                    payload.extend_from_slice(&name[..name.len().min(MAX_SD_PATH)]);
                }

                Frame::new(kind::LIST_SD_REPLY, payload)
            }
            Message::SdList(SdList::Failed(status)) => {
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&u32::MAX.to_be_bytes());
                payload.extend_from_slice(&0u32.to_be_bytes());
                Frame::new(kind::LIST_SD_REPLY, payload)
            }
            Message::SdRead(read) => {
                let mut payload = Vec::new();

                match read {
                    SdRead::Data { size, bytes } => {
                        payload.extend_from_slice(&LOG_STATUS_OK.to_be_bytes());
                        payload.extend_from_slice(&size.to_be_bytes());
                        payload.extend_from_slice(bytes);
                    }
                    SdRead::Refused => payload.extend_from_slice(&LOG_STATUS_REFUSED.to_be_bytes()),
                    SdRead::Failed(status) => payload.extend_from_slice(&status.to_be_bytes()),
                }

                Frame::new(kind::READ_SD_REPLY, payload)
            }
            Message::SdWrite(write) => {
                let (status, size) = match write {
                    SdWrite::Written { size } => (LOG_STATUS_OK, *size),
                    SdWrite::Refused => (LOG_STATUS_REFUSED, 0),
                    SdWrite::Failed(status) => (*status, 0),
                };
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&size.to_be_bytes());
                Frame::new(kind::WRITE_SD_REPLY, payload)
            }
            Message::SdRemove(status) => {
                Frame::new(kind::REMOVE_SD_REPLY, sd_status_payload(*status))
            }
            Message::SdRename(status) => {
                Frame::new(kind::RENAME_SD_REPLY, sd_status_payload(*status))
            }
            Message::SdMakeDirectory(status) => {
                Frame::new(kind::MAKE_SD_DIRECTORY_REPLY, sd_status_payload(*status))
            }
            Message::BspRead { status, bytes } => {
                let mut payload = status.to_be_bytes().to_vec();

                if *status == 0 {
                    payload.extend_from_slice(bytes);
                }

                Frame::new(kind::READ_BSP_REPLY, payload)
            }
            Message::LedPulse { status, ticket } => {
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&if *status == 0 { *ticket } else { 0 }.to_be_bytes());
                Frame::new(kind::PULSE_LED_REPLY, payload)
            }
            Message::LedRestore { status } => {
                Frame::new(kind::RESTORE_LED_REPLY, status.to_be_bytes().to_vec())
            }
            Message::DrhReset { status } => {
                Frame::new(kind::RESET_DRH_REPLY, status.to_be_bytes().to_vec())
            }
            Message::FanMode { status } => {
                Frame::new(kind::SET_FAN_MODE_REPLY, status.to_be_bytes().to_vec())
            }
            Message::DrcPairingStarted { status, code } => {
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&code.to_bytes());
                Frame::new(kind::START_DRC_PAIRING_REPLY, payload)
            }
            Message::DrcPairingStopped { status } => {
                Frame::new(kind::STOP_DRC_PAIRING_REPLY, status.to_be_bytes().to_vec())
            }
            Message::DrcPairingStatus { status, pairing } => {
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&pairing.wps.to_be_bytes());
                payload.extend_from_slice(&pairing.drcs.to_be_bytes());
                payload.extend_from_slice(&pairing.code.to_bytes());
                Frame::new(kind::DRC_PAIRING_STATUS_REPLY, payload)
            }
            Message::DrcWlanSettings { status, settings } => {
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(&settings.bytes);
                payload.resize(DRC_WLAN_SETTINGS_REPLY_SIZE, 0);
                Frame::new(kind::DRC_WLAN_SETTINGS_REPLY, payload)
            }
            Message::CpuTimes(cores) => {
                let mut payload = (CPU_CORES as u32).to_be_bytes().to_vec();

                for core in cores {
                    payload.extend_from_slice(&(core.status as u32).to_be_bytes());
                    payload.extend_from_slice(&core.idle_ticks.to_be_bytes());
                    payload.extend_from_slice(&core.idle_started.to_be_bytes());
                }

                Frame::new(kind::CPU_TIMES_REPLY, payload)
            }
            Message::BspLedStatus(status) => {
                let state: u32 = match status.state {
                    BspLedState::Idle => 0,
                    BspLedState::Queued => 1,
                    BspLedState::Active => 2,
                    BspLedState::Restored => 3,
                    BspLedState::Failed => 4,
                    BspLedState::Cancelled => 5,
                };

                let mut payload = status.ticket.to_be_bytes().to_vec();
                payload.extend_from_slice(&state.to_be_bytes());
                payload.extend_from_slice(&status.error.to_be_bytes());
                payload.extend_from_slice(&status.color.to_be_bytes());
                payload.extend_from_slice(&status.original.to_be_bytes());
                payload.extend_from_slice(&status.duration_ms.to_be_bytes());
                Frame::new(kind::BSP_LED_STATUS_REPLY, payload)
            }
            Message::WriteMemory(WriteResult::Written(bytes)) => {
                let mut payload = WRITE_STATUS_WRITTEN.to_be_bytes().to_vec();
                payload.extend_from_slice(bytes);
                Frame::new(kind::WRITE_MEMORY_REPLY, payload)
            }
            Message::WriteMemory(WriteResult::Refused) => Frame::new(
                kind::WRITE_MEMORY_REPLY,
                WRITE_STATUS_REFUSED.to_be_bytes().to_vec(),
            ),
            Message::FindThreads(ThreadScan::Found { next, threads }) => {
                let mut payload = SCAN_STATUS_OK.to_be_bytes().to_vec();
                payload.extend_from_slice(&next.to_be_bytes());
                payload.extend_from_slice(&(threads.len() as u32).to_be_bytes());

                for thread in threads {
                    payload.extend_from_slice(&thread.to_be_bytes());
                }

                Frame::new(kind::FIND_THREADS_REPLY, payload)
            }
            Message::FindThreads(ThreadScan::Refused) => Frame::new(
                kind::FIND_THREADS_REPLY,
                SCAN_STATUS_REFUSED.to_be_bytes().to_vec(),
            ),
            Message::DisplayTrace(trace) => {
                Frame::new(kind::DISPLAY_TRACE_REPLY, encode_display_trace(trace))
            }
            Message::Crash { number } => Frame::new(kind::CRASH, number.to_be_bytes().to_vec()),
            Message::Error(code) => Frame::new(kind::ERROR, code.to_u32().to_be_bytes().to_vec()),
        }
    }

    /// The crash text is the syslog's, so bytes that are not UTF-8 are replaced
    pub fn from_frame(frame: &Frame) -> Result<Self, Error> {
        let payload = &frame.payload;

        match frame.kind {
            kind::HELLO_REPLY if payload.len() >= 4 => Ok(Message::Hello {
                version: u16::from_be_bytes([payload[0], payload[1]]),
                name: String::from_utf8_lossy(&payload[4..]).into_owned(),
            }),
            kind::READ_MEMORY_REPLY if payload.len() >= 4 => match word(payload) {
                READ_STATUS_OK => Ok(Message::ReadMemory(MemoryRead::Data(payload[4..].to_vec()))),
                READ_STATUS_REFUSED if payload.len() == 4 => {
                    Ok(Message::ReadMemory(MemoryRead::Refused))
                }
                _ => Err(bad_payload(frame)),
            },
            kind::CRASH_REPORT_REPLY if payload.len() >= 4 => Ok(Message::CrashReport {
                number: word(payload),
                text: String::from_utf8_lossy(&payload[4..]).into_owned(),
            }),
            kind::RESTART_REPLY if payload.is_empty() => Ok(Message::Restarting),
            kind::POWERING_OFF_REPLY if payload.is_empty() => Ok(Message::PoweringOff),
            kind::LIST_SYSTEM_LOGS_REPLY if payload.len() >= 8 => {
                decode_log_list(payload).ok_or_else(|| bad_payload(frame))
            }
            kind::READ_SYSTEM_LOG_REPLY if payload.len() >= 4 => match word(payload) {
                LOG_STATUS_OK => Ok(Message::SystemLog(LogRead::Data(payload[4..].to_vec()))),
                LOG_STATUS_REFUSED if payload.len() == 4 => {
                    Ok(Message::SystemLog(LogRead::Refused))
                }
                status if payload.len() == 4 => Ok(Message::SystemLog(LogRead::Failed(status))),
                _ => Err(bad_payload(frame)),
            },
            kind::MEMORY_REGIONS_REPLY => decode_memory_regions(payload)
                .map(Message::MemoryRegions)
                .ok_or_else(|| bad_payload(frame)),
            kind::CPU_TIMES_REPLY
                if payload.len() == 4 + CPU_CORES * CPU_CORE_SIZE
                    && word(payload) as usize == CPU_CORES =>
            {
                let mut cores = [CpuCoreTime {
                    status: CpuStatus::Ok,
                    idle_ticks: 0,
                    idle_started: 0,
                }; CPU_CORES];

                for (core, entry) in cores
                    .iter_mut()
                    .zip(payload[4..].as_chunks::<CPU_CORE_SIZE>().0)
                {
                    let status =
                        CpuStatus::from_u32(word(entry)).ok_or_else(|| bad_payload(frame))?;
                    let idle_ticks = u64::from_be_bytes(entry[4..12].try_into().unwrap());
                    let idle_started = u64::from_be_bytes(entry[12..20].try_into().unwrap());
                    if status != CpuStatus::Ok && (idle_ticks != 0 || idle_started != 0) {
                        return Err(bad_payload(frame));
                    }

                    *core = CpuCoreTime {
                        status,
                        idle_ticks,
                        idle_started,
                    };
                }

                Ok(Message::CpuTimes(cores))
            }
            kind::LED_STATUS_REPLY if payload.len() == LED_STATUS_SIZE => {
                let state = match word(payload) {
                    0 => LedState::Waiting,
                    1 => LedState::Starting,
                    2 => LedState::Alternating,
                    3 => LedState::Failed,
                    4 => LedState::Disabled,
                    _ => return Err(bad_payload(frame)),
                };

                let value = word(&payload[12..]);
                if value > u32::from(u8::MAX) {
                    return Err(bad_payload(frame));
                }

                Ok(Message::LedStatus(LedStatus {
                    state,
                    last_error: i32::from_be_bytes(payload[4..8].try_into().unwrap()),
                    transitions: word(&payload[8..]),
                    value: value as u8,
                }))
            }
            kind::LIST_SD_REPLY if payload.len() >= 12 => {
                let status = word(payload);
                let next = word(&payload[4..]);
                let count = word(&payload[8..]) as usize;
                if count > usize::from(SD_LIST_LIMIT) {
                    return Err(bad_payload(frame));
                }

                if status != LOG_STATUS_OK {
                    return (next == u32::MAX && count == 0 && payload.len() == 12)
                        .then_some(Message::SdList(SdList::Failed(status)))
                        .ok_or_else(|| bad_payload(frame));
                }

                let mut entries = Vec::new();
                let mut rest = &payload[12..];

                for _ in 0..count {
                    if rest.len() < 9 {
                        return Err(bad_payload(frame));
                    }

                    let size = word(rest);
                    let flags = word(&rest[4..]);
                    let name_len = usize::from(rest[8]);
                    let name_bytes = &rest[9..9 + name_len.min(rest.len().saturating_sub(9))];

                    if flags > 1
                        || name_len == 0
                        || rest.len() < 9 + name_len
                        || name_bytes.iter().any(|byte| {
                            !(0x20..=0x7e).contains(byte) || *byte == b'/' || *byte == b'\\'
                        })
                        || name_bytes == b"."
                        || name_bytes == b".."
                    {
                        return Err(bad_payload(frame));
                    }

                    let name = std::str::from_utf8(name_bytes)
                        .map_err(|_| bad_payload(frame))?
                        .to_owned();
                    entries.push(SdEntry {
                        name,
                        size,
                        directory: flags == 1,
                    });

                    rest = &rest[9 + name_len..];
                }

                if !rest.is_empty() {
                    return Err(bad_payload(frame));
                }

                Ok(Message::SdList(SdList::Entries {
                    next_offset: (next != u32::MAX).then_some(next),
                    entries,
                }))
            }
            kind::READ_SD_REPLY if payload.len() >= 4 => match word(payload) {
                LOG_STATUS_OK if payload.len() >= 8 => Ok(Message::SdRead(SdRead::Data {
                    size: word(&payload[4..]),
                    bytes: payload[8..].to_vec(),
                })),
                LOG_STATUS_REFUSED if payload.len() == 4 => Ok(Message::SdRead(SdRead::Refused)),
                status if payload.len() == 4 => Ok(Message::SdRead(SdRead::Failed(status))),
                _ => Err(bad_payload(frame)),
            },
            kind::WRITE_SD_REPLY if payload.len() == 8 => {
                match (word(payload), word(&payload[4..])) {
                    (LOG_STATUS_OK, size) => Ok(Message::SdWrite(SdWrite::Written { size })),
                    (LOG_STATUS_REFUSED, 0) => Ok(Message::SdWrite(SdWrite::Refused)),
                    (status, 0) => Ok(Message::SdWrite(SdWrite::Failed(status))),
                    _ => Err(bad_payload(frame)),
                }
            }
            kind::REMOVE_SD_REPLY if payload.len() == 4 => {
                Ok(Message::SdRemove(sd_status(payload)))
            }
            kind::RENAME_SD_REPLY if payload.len() == 4 => {
                Ok(Message::SdRename(sd_status(payload)))
            }
            kind::MAKE_SD_DIRECTORY_REPLY if payload.len() == 4 => {
                Ok(Message::SdMakeDirectory(sd_status(payload)))
            }
            kind::READ_BSP_REPLY if payload.len() >= 4 => {
                let status = i32::from_be_bytes(payload[..4].try_into().unwrap());
                if status == 0 {
                    Ok(Message::BspRead {
                        status,
                        bytes: payload[4..].to_vec(),
                    })
                } else if payload.len() == 4 {
                    Ok(Message::BspRead {
                        status,
                        bytes: Vec::new(),
                    })
                } else {
                    Err(bad_payload(frame))
                }
            }
            kind::PULSE_LED_REPLY if payload.len() == 8 => {
                let status = i32::from_be_bytes(payload[..4].try_into().unwrap());
                let ticket = word(&payload[4..]);
                if status != 0 && ticket != 0 {
                    return Err(bad_payload(frame));
                }

                Ok(Message::LedPulse { status, ticket })
            }
            kind::RESTORE_LED_REPLY if payload.len() == 4 => Ok(Message::LedRestore {
                status: i32::from_be_bytes(payload[..4].try_into().unwrap()),
            }),
            kind::RESET_DRH_REPLY if payload.len() == 4 => Ok(Message::DrhReset {
                status: i32::from_be_bytes(payload[..4].try_into().unwrap()),
            }),
            kind::SET_FAN_MODE_REPLY if payload.len() == 4 => Ok(Message::FanMode {
                status: i32::from_be_bytes(payload[..4].try_into().unwrap()),
            }),
            kind::START_DRC_PAIRING_REPLY if payload.len() == 4 + DRC_PAIR_CODE_SIZE => {
                Ok(Message::DrcPairingStarted {
                    status: word(payload) as i32,
                    code: DrcPairCode::from_bytes(&payload[4..]),
                })
            }
            kind::STOP_DRC_PAIRING_REPLY if payload.len() == 4 => Ok(Message::DrcPairingStopped {
                status: word(payload) as i32,
            }),
            kind::DRC_PAIRING_STATUS_REPLY if payload.len() == 12 + DRC_PAIR_CODE_SIZE => {
                Ok(Message::DrcPairingStatus {
                    status: word(payload) as i32,
                    pairing: DrcPairingStatus {
                        wps: word(&payload[4..]),
                        drcs: word(&payload[8..]),
                        code: DrcPairCode::from_bytes(&payload[12..]),
                    },
                })
            }
            kind::DRC_WLAN_SETTINGS_REPLY if payload.len() == DRC_WLAN_SETTINGS_REPLY_SIZE => {
                Ok(Message::DrcWlanSettings {
                    status: word(payload) as i32,
                    settings: DrcWlanSettings {
                        bytes: payload[4..4 + DrcWlanSettings::SIZE].try_into().unwrap(),
                    },
                })
            }
            kind::BSP_LED_STATUS_REPLY if payload.len() == BSP_LED_STATUS_SIZE => {
                let state = match word(&payload[4..]) {
                    0 => BspLedState::Idle,
                    1 => BspLedState::Queued,
                    2 => BspLedState::Active,
                    3 => BspLedState::Restored,
                    4 => BspLedState::Failed,
                    5 => BspLedState::Cancelled,
                    _ => return Err(bad_payload(frame)),
                };

                Ok(Message::BspLedStatus(BspLedStatus {
                    ticket: word(payload),
                    state,
                    error: i32::from_be_bytes(payload[8..12].try_into().unwrap()),
                    color: word(&payload[12..]),
                    original: word(&payload[16..]),
                    duration_ms: word(&payload[20..]),
                }))
            }
            kind::WRITE_MEMORY_REPLY if payload.len() >= 4 => match word(payload) {
                WRITE_STATUS_WRITTEN => Ok(Message::WriteMemory(WriteResult::Written(
                    payload[4..].to_vec(),
                ))),
                WRITE_STATUS_REFUSED if payload.len() == 4 => {
                    Ok(Message::WriteMemory(WriteResult::Refused))
                }
                _ => Err(bad_payload(frame)),
            },
            kind::FIND_THREADS_REPLY if payload.len() >= 4 => match word(payload) {
                SCAN_STATUS_OK if payload.len() >= SCAN_HEADER => {
                    let count = word(&payload[8..]);
                    if count > MAX_SCAN_THREADS || payload.len() != SCAN_HEADER + 4 * count as usize
                    {
                        return Err(bad_payload(frame));
                    }

                    Ok(Message::FindThreads(ThreadScan::Found {
                        next: word(&payload[4..]),
                        threads: payload[SCAN_HEADER..]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|bytes| word(bytes))
                            .collect(),
                    }))
                }
                // The agent may send the whole header with a zero count
                SCAN_STATUS_REFUSED
                    if payload.len() == 4
                        || (payload.len() == SCAN_HEADER && word(&payload[8..]) == 0) =>
                {
                    Ok(Message::FindThreads(ThreadScan::Refused))
                }
                _ => Err(bad_payload(frame)),
            },
            kind::DISPLAY_TRACE_REPLY => decode_display_trace(payload)
                .map(Message::DisplayTrace)
                .ok_or_else(|| bad_payload(frame)),
            kind::CRASH if payload.len() == 4 => Ok(Message::Crash {
                number: word(payload),
            }),
            kind::ERROR if payload.len() == 4 => {
                Ok(Message::Error(ErrorCode::from_u32(word(payload))))
            }
            kind::HELLO_REPLY
            | kind::READ_MEMORY_REPLY
            | kind::CRASH_REPORT_REPLY
            | kind::RESTART_REPLY
            | kind::LIST_SYSTEM_LOGS_REPLY
            | kind::READ_SYSTEM_LOG_REPLY
            | kind::LED_STATUS_REPLY
            | kind::LIST_SD_REPLY
            | kind::READ_SD_REPLY
            | kind::WRITE_SD_REPLY
            | kind::REMOVE_SD_REPLY
            | kind::RENAME_SD_REPLY
            | kind::MAKE_SD_DIRECTORY_REPLY
            | kind::READ_BSP_REPLY
            | kind::PULSE_LED_REPLY
            | kind::RESTORE_LED_REPLY
            | kind::RESET_DRH_REPLY
            | kind::SET_FAN_MODE_REPLY
            | kind::START_DRC_PAIRING_REPLY
            | kind::STOP_DRC_PAIRING_REPLY
            | kind::DRC_PAIRING_STATUS_REPLY
            | kind::DRC_WLAN_SETTINGS_REPLY
            | kind::BSP_LED_STATUS_REPLY
            | kind::POWERING_OFF_REPLY
            | kind::CPU_TIMES_REPLY
            | kind::WRITE_MEMORY_REPLY
            | kind::FIND_THREADS_REPLY
            | kind::CRASH
            | kind::ERROR => Err(bad_payload(frame)),
            other => Err(Error::UnknownType(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_round_trip(request: Request) {
        let frame = request.to_frame();
        let bytes = frame.encode().unwrap();
        let decoded = Frame::read_from(&mut bytes.as_slice()).unwrap();
        assert_eq!(Request::from_frame(&decoded).unwrap(), request);
    }

    fn message_round_trip(message: Message) {
        let frame = message.to_frame();
        let bytes = frame.encode().unwrap();
        let decoded = Frame::read_from(&mut bytes.as_slice()).unwrap();
        assert_eq!(Message::from_frame(&decoded).unwrap(), message);
    }

    #[test]
    fn bsp_catalog_uses_the_named_attribute_paths() {
        assert_eq!(BspAttribute::SmcRevision.entity(), "SMC/ProgramRevision");
        assert_eq!(
            BspAttribute::NotificationLed.entity(),
            "SMC/NotificationLED"
        );
        assert_eq!(BspAttribute::RtcCounter.entity(), "RTC/RTC_COUNTER");
        assert_eq!(
            BspAttribute::PpcCore1Properties.entity(),
            "PPC[1]/CoreProperties"
        );
        assert_eq!(
            BspAttribute::from_name("SMC/NotificationLED"),
            Some(BspAttribute::NotificationLed)
        );
        assert_eq!(
            BspAttribute::from_name("RTC/RTC_COUNTER"),
            Some(BspAttribute::RtcCounter)
        );
    }

    #[test]
    fn requests_round_trip() {
        request_round_trip(Request::Hello);
        request_round_trip(Request::ReadMemory {
            address: 0x5050_7d00,
            length: 0x10000,
        });

        request_round_trip(Request::CrashReport);
        request_round_trip(Request::Restart);
        request_round_trip(Request::ListSystemLogs);
        request_round_trip(Request::ReadSystemLog {
            offset: 0x1000,
            length: 0x10000,
            name: "87.log".into(),
        });

        request_round_trip(Request::MemoryRegions);
        request_round_trip(Request::LedStatus);
        request_round_trip(Request::PowerOff);
        request_round_trip(Request::ListSd {
            path: "/vol/external01".into(),
            offset: 0,
        });

        request_round_trip(Request::ReadSd {
            path: "/vol/external01/apps/test.rpx".into(),
            offset: 0x1000,
            length: 0x10000,
        });
        request_round_trip(Request::WriteSd {
            path: "/vol/external01/apps/test.rpx".into(),
            offset: 0x10000,
            data: vec![1; 0x1000],
        });
        request_round_trip(Request::WriteSd {
            path: "/vol/external01/empty".into(),
            offset: 0,
            data: Vec::new(),
        });
        request_round_trip(Request::RemoveSd {
            path: "/vol/external01/old".into(),
        });
        request_round_trip(Request::RenameSd {
            from: "/vol/external01/a".into(),
            to: "/vol/external01/apps/b".into(),
        });
        request_round_trip(Request::MakeSdDirectory {
            path: "/vol/external01/new".into(),
        });
        request_round_trip(Request::ReadBsp { id: 16 });
        request_round_trip(Request::PulseLed {
            color: BSP_LED_BLUE,
            duration_ms: 1000,
        });

        request_round_trip(Request::PulseLed {
            color: BSP_LED_MASK,
            duration_ms: 0,
        });

        request_round_trip(Request::RestoreLed { ticket: 0x1234 });
        request_round_trip(Request::BspLedStatus);
        request_round_trip(Request::ResetDrh {
            mode: DrhReset::Hold.mode(),
        });
        request_round_trip(Request::SetFanMode { mode: 1 });
        request_round_trip(Request::StartDrcPairing {
            slot: 1,
            seconds: 120,
        });
        request_round_trip(Request::StopDrcPairing);
        request_round_trip(Request::DrcPairingStatus);
        request_round_trip(Request::DrcWlanSettings);
    }

    fn log_file(name: &str, size: u32) -> LogFile {
        LogFile {
            name: name.into(),
            size,
            created: 0x0123_4567_89ab_cdef,
            modified: 0xfedc_ba98_7654_3210,
        }
    }

    #[test]
    fn system_log_messages_round_trip() {
        message_round_trip(Message::SystemLogs(LogList::Files(vec![
            log_file("meta.bin", 4),
            log_file("87.log", 0x2f10),
            log_file("87.dsc", 0x200),
        ])));
        message_round_trip(Message::SystemLogs(LogList::Files(Vec::new())));
        message_round_trip(Message::SystemLogs(LogList::Failed(0xfffc_ffe9)));
        message_round_trip(Message::SystemLog(LogRead::Data(vec![1, 2, 3])));
        message_round_trip(Message::SystemLog(LogRead::Data(Vec::new())));
        message_round_trip(Message::SystemLog(LogRead::Refused));
        message_round_trip(Message::SystemLog(LogRead::Failed(0xfffc_ffe9)));
    }

    #[test]
    fn memory_regions_round_trip_and_validate_wire_data() {
        let regions = vec![
            MemoryRegion {
                start: 0,
                end_exclusive: 0x0200_0000,
                method: ReadMethod::KernelRead32,
            },
            MemoryRegion {
                start: 0x5000_0000,
                end_exclusive: 0x9000_0000,
                method: ReadMethod::McpLoads,
            },
        ];
        message_round_trip(Message::MemoryRegions(regions.clone()));

        assert_eq!(
            Request::MemoryRegions.to_frame(),
            Frame::new(0x07, Vec::new())
        );
        assert_eq!(
            Message::MemoryRegions(regions).to_frame(),
            Frame::new(
                0x87,
                vec![
                    0, 0, 0, 2, 0, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0, 0x50, 0, 0, 0, 0x90, 0, 0,
                    0, 0, 0, 0, 1,
                ]
            )
        );

        for payload in [
            vec![],
            vec![0, 0, 0],
            vec![0, 0, 0, 1],
            vec![0, 0, 0, 0, 0],
            vec![0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0],
            vec![0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0],
            vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2],
        ] {
            assert!(matches!(
                Message::from_frame(&Frame::new(kind::MEMORY_REGIONS_REPLY, payload.clone())),
                Err(Error::BadPayload { .. })
            ));
        }
    }

    #[test]
    fn cpu_times_have_exact_wire_encoding_and_strict_decoding() {
        assert_eq!(Request::CpuTimes.to_frame(), Frame::new(0x0f, Vec::new()));
        assert_eq!(
            Request::from_frame(&Frame::new(0x0f, Vec::new())).unwrap(),
            Request::CpuTimes
        );
        assert!(Request::from_frame(&Frame::new(0x0f, vec![0])).is_err());

        let cores = [
            CpuCoreTime {
                status: CpuStatus::Ok,
                idle_ticks: 0x0102_0304_0506_0708,
                idle_started: 0,
            },
            CpuCoreTime {
                status: CpuStatus::BadTag,
                idle_ticks: 0,
                idle_started: 0,
            },
            CpuCoreTime {
                status: CpuStatus::Ok,
                idle_ticks: 5,
                idle_started: 0x90,
            },
        ];
        let frame = Message::CpuTimes(cores).to_frame();

        assert_eq!(frame.kind, 0x8f);
        assert_eq!(frame.payload.len(), 64);
        assert_eq!(
            &frame.payload[..24],
            &[
                0, 0, 0, 3, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(&frame.payload[24..28], &[0, 0, 0, 3]);
        assert_eq!(
            Message::from_frame(&frame).unwrap(),
            Message::CpuTimes(cores)
        );

        let mut unknown_status = frame.payload.clone();
        unknown_status[7] = 9;
        let mut failed_with_times = frame.payload.clone();
        failed_with_times[27 + 8] = 1;
        let mut wrong_count = frame.payload.clone();
        wrong_count[3] = 2;

        for payload in [
            vec![],
            frame.payload[..63].to_vec(),
            [frame.payload.clone(), vec![0]].concat(),
            wrong_count,
            unknown_status,
            failed_with_times,
        ] {
            assert!(Message::from_frame(&Frame::new(0x8f, payload)).is_err());
        }
    }

    #[test]
    fn led_status_has_exact_wire_encoding_and_strict_decoding() {
        assert_eq!(Request::LedStatus.to_frame(), Frame::new(0x08, Vec::new()));
        let status = LedStatus {
            state: LedState::Alternating,
            last_error: -5,
            transitions: 0x1234_5678,
            value: 0xa5,
        };

        let frame = Message::LedStatus(status).to_frame();

        assert_eq!(frame.kind, 0x88);
        assert_eq!(
            frame.payload,
            [
                0, 0, 0, 2, 0xff, 0xff, 0xff, 0xfb, 0x12, 0x34, 0x56, 0x78, 0, 0, 0, 0xa5
            ]
        );
        assert_eq!(
            Message::from_frame(&frame).unwrap(),
            Message::LedStatus(status)
        );

        let disabled = [vec![0, 0, 0, 4], vec![0; 12]].concat();
        assert_eq!(
            Message::from_frame(&Frame::new(0x88, disabled)).unwrap(),
            Message::LedStatus(LedStatus {
                state: LedState::Disabled,
                last_error: 0,
                transitions: 0,
                value: 0,
            })
        );

        for payload in [
            vec![],
            vec![0; 15],
            vec![0; 17],
            [vec![0, 0, 0, 5], vec![0; 12]].concat(),
            [vec![0, 0, 0, 0], vec![0; 8], vec![0, 0, 1, 0]].concat(),
        ] {
            assert!(Message::from_frame(&Frame::new(0x88, payload)).is_err());
        }
    }

    #[test]
    fn system_log_wire_format() {
        assert_eq!(
            Request::ListSystemLogs.to_frame(),
            Frame::new(0x05, Vec::new())
        );
        assert_eq!(
            Request::ReadSystemLog {
                offset: 2,
                length: 0x10,
                name: "1.dsc".into()
            }
            .to_frame(),
            Frame::new(
                0x06,
                vec![0, 0, 0, 2, 0, 0, 0, 0x10, 5, b'1', b'.', b'd', b's', b'c']
            )
        );

        assert_eq!(
            Message::SystemLogs(LogList::Files(vec![log_file("a", 7)])).to_frame(),
            Frame::new(
                0x85,
                vec![
                    0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 7, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd,
                    0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10, 1, b'a'
                ]
            )
        );
        assert_eq!(
            Message::SystemLogs(LogList::Failed(0xfffc_ffe9)).to_frame(),
            Frame::new(0x85, vec![0xff, 0xfc, 0xff, 0xe9, 0, 0, 0, 0])
        );
        assert_eq!(
            Message::SystemLog(LogRead::Data(vec![9])).to_frame(),
            Frame::new(0x86, vec![0, 0, 0, 0, 9])
        );
        assert_eq!(
            Message::SystemLog(LogRead::Refused).to_frame(),
            Frame::new(0x86, vec![0, 0, 0, 1])
        );
    }

    #[test]
    fn system_log_payloads_that_do_not_fit_are_rejected() {
        for frame in [
            Frame::new(kind::LIST_SYSTEM_LOGS, vec![0]),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0; 8]),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0, 0, 0, 0, 0, 0, 0, 0, 2, b'a']),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0, 0, 0, 0, 0, 0, 0, 0, 0, b'a']),
        ] {
            assert!(
                matches!(Request::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }

        let entry = [
            0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 1, b'a',
        ];
        let header = |status: u32, count: u32| {
            let mut payload = status.to_be_bytes().to_vec();
            payload.extend_from_slice(&count.to_be_bytes());
            payload
        };

        let with_entry = |count: u32, extra: &[u8]| {
            let mut payload = header(0, count);
            payload.extend_from_slice(&entry);
            payload.extend_from_slice(extra);
            payload
        };

        for payload in [
            vec![0; 7],
            with_entry(2, &[]),
            with_entry(1, &[0]),
            header(0, 1),
            [header(0, 1), entry[..20].to_vec()].concat(),
            [header(0, 1), entry[..20].to_vec(), vec![5, b'a']].concat(),
            header(0xfffc_ffe9, 1),
            [header(0xfffc_ffe9, 0), vec![0]].concat(),
        ] {
            let frame = Frame::new(kind::LIST_SYSTEM_LOGS_REPLY, payload);

            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }

        for payload in [
            vec![0, 0, 0],
            vec![0, 0, 0, 1, 7],
            vec![0xff, 0xfc, 0xff, 0xe9, 7],
        ] {
            let frame = Frame::new(kind::READ_SYSTEM_LOG_REPLY, payload);

            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn messages_round_trip() {
        message_round_trip(Message::Hello {
            version: 1,
            name: "agent".into(),
        });

        message_round_trip(Message::ReadMemory(MemoryRead::Data(vec![0, 1, 2, 255])));
        message_round_trip(Message::ReadMemory(MemoryRead::Data(Vec::new())));
        message_round_trip(Message::ReadMemory(MemoryRead::Refused));
        message_round_trip(Message::CrashReport {
            number: 2,
            text: "text\nmore".into(),
        });

        message_round_trip(Message::CrashReport {
            number: 0,
            text: String::new(),
        });

        message_round_trip(Message::Restarting);
        message_round_trip(Message::PoweringOff);
        message_round_trip(Message::SdList(SdList::Entries {
            next_offset: Some(16),
            entries: vec![SdEntry {
                name: "apps".into(),
                size: 0,
                directory: true,
            }],
        }));

        message_round_trip(Message::SdList(SdList::Failed(0xffff_fff0)));
        message_round_trip(Message::SdRead(SdRead::Data {
            size: 3,
            bytes: vec![1, 2, 3],
        }));

        message_round_trip(Message::SdRead(SdRead::Refused));
        message_round_trip(Message::SdRead(SdRead::Failed(0xffff_fff0)));
        message_round_trip(Message::SdWrite(SdWrite::Written { size: 0x2000 }));
        message_round_trip(Message::SdWrite(SdWrite::Refused));
        message_round_trip(Message::SdWrite(SdWrite::Failed(0xffff_fff0)));
        for status in [
            SdStatus::Done,
            SdStatus::Refused,
            SdStatus::Failed(0xffff_fff0),
        ] {
            message_round_trip(Message::SdRemove(status));
            message_round_trip(Message::SdRename(status));
            message_round_trip(Message::SdMakeDirectory(status));
        }
        message_round_trip(Message::BspRead {
            status: 0,
            bytes: vec![1; 148],
        });

        message_round_trip(Message::BspRead {
            status: -5,
            bytes: Vec::new(),
        });

        message_round_trip(Message::LedPulse {
            status: 0,
            ticket: 0x1234,
        });

        message_round_trip(Message::LedPulse {
            status: -5,
            ticket: 0,
        });

        message_round_trip(Message::LedRestore { status: 0 });
        message_round_trip(Message::LedRestore { status: -1004 });
        message_round_trip(Message::DrhReset { status: 0 });
        message_round_trip(Message::DrhReset { status: -1004 });
        message_round_trip(Message::FanMode { status: 0 });
        message_round_trip(Message::FanMode { status: -1004 });
        let code = DrcPairCode {
            code: 2301,
            mac: [0x18, 0x2a, 0x7b, 1, 2, 0xb1],
        };
        message_round_trip(Message::DrcPairingStarted { status: 0, code });
        message_round_trip(Message::DrcPairingStarted {
            status: 0xffe3_1b5e_u32 as i32,
            code,
        });
        message_round_trip(Message::DrcPairingStopped { status: -1004 });
        message_round_trip(Message::DrcPairingStatus {
            status: 0,
            pairing: DrcPairingStatus {
                wps: 2,
                drcs: 1,
                code,
            },
        });
        message_round_trip(Message::DrcWlanSettings {
            status: 0,
            settings: DrcWlanSettings {
                bytes: std::array::from_fn(|index| index as u8),
            },
        });
        message_round_trip(Message::BspLedStatus(BspLedStatus {
            ticket: 1,
            state: BspLedState::Active,
            error: -7,
            color: BSP_LED_PURPLE,
            original: 8,
            duration_ms: 1000,
        }));

        message_round_trip(Message::Crash { number: 7 });

        for code in [
            ErrorCode::UnknownType,
            ErrorCode::BadLength,
            ErrorCode::BadHeader,
            ErrorCode::Other(9),
        ] {
            message_round_trip(Message::Error(code));
        }
    }

    #[test]
    fn bsp_wire_bytes_and_malformed_replies() {
        assert_eq!(
            Request::ReadBsp { id: 16 }.to_frame(),
            Frame::new(0x0b, vec![0, 0, 0, 16])
        );
        assert_eq!(
            Request::PulseLed {
                color: BSP_LED_BLUE,
                duration_ms: 1000
            }
            .to_frame(),
            Frame::new(0x0c, vec![0, 0, 0, 0x20, 0, 0, 3, 0xe8])
        );

        assert_eq!(Request::BspLedStatus.to_frame(), Frame::new(0x0d, vec![]));
        assert_eq!(
            Message::BspRead {
                status: 0,
                bytes: vec![0xaa, 0x55]
            }
            .to_frame(),
            Frame::new(0x8b, vec![0, 0, 0, 0, 0xaa, 0x55])
        );

        assert_eq!(
            Message::BspRead {
                status: -5,
                bytes: vec![1]
            }
            .to_frame(),
            Frame::new(0x8b, vec![0xff, 0xff, 0xff, 0xfb])
        );

        assert_eq!(
            Message::LedPulse {
                status: 0,
                ticket: 7
            }
            .to_frame(),
            Frame::new(0x8c, vec![0, 0, 0, 0, 0, 0, 0, 7])
        );

        assert_eq!(
            Request::RestoreLed { ticket: 7 }.to_frame(),
            Frame::new(0x10, vec![0, 0, 0, 7])
        );
        assert_eq!(
            Message::LedRestore { status: -1004 }.to_frame(),
            Frame::new(0x90, vec![0xff, 0xff, 0xfc, 0x14])
        );
        assert_eq!(
            Request::ResetDrh {
                mode: DrhReset::Reset.mode()
            }
            .to_frame(),
            Frame::new(0x18, vec![0, 0, 0, 4])
        );
        assert_eq!(
            Message::DrhReset { status: -1004 }.to_frame(),
            Frame::new(0x98, vec![0xff, 0xff, 0xfc, 0x14])
        );
        assert_eq!(
            Request::SetFanMode { mode: 1 }.to_frame(),
            Frame::new(0x19, vec![0, 0, 0, 1])
        );
        assert_eq!(
            Request::StartDrcPairing {
                slot: 1,
                seconds: 120
            }
            .to_frame(),
            Frame::new(0x1a, vec![0, 0, 0, 1, 0, 0, 0, 120])
        );
        assert_eq!(
            Message::DrcPairingStarted {
                status: 0,
                code: DrcPairCode {
                    code: 2301,
                    mac: [0x18, 0x2a, 0x7b, 1, 2, 0xb1],
                },
            }
            .to_frame(),
            Frame::new(
                0x9a,
                vec![
                    0, 0, 0, 0, 0, 0, 0x08, 0xfd, 0x18, 0x2a, 0x7b, 1, 2, 0xb1, 0, 0
                ]
            )
        );
        assert!(Message::from_frame(&Frame::new(0x9c, vec![0; 23])).is_err());
        assert_eq!(
            Request::DrcWlanSettings.to_frame(),
            Frame::new(0x1d, Vec::new())
        );
        assert!(Message::from_frame(&Frame::new(0x9d, vec![0; 117])).is_err());

        let status = BspLedStatus {
            ticket: 7,
            state: BspLedState::Active,
            error: -5,
            color: 0x20,
            original: 8,
            duration_ms: 1000,
        };

        assert_eq!(
            Message::BspLedStatus(status).to_frame().payload,
            vec![
                0, 0, 0, 7, 0, 0, 0, 2, 0xff, 0xff, 0xff, 0xfb, 0, 0, 0, 0x20, 0, 0, 0, 8, 0, 0, 3,
                0xe8
            ]
        );

        for frame in [
            Frame::new(0x8b, vec![0, 0, 0]),
            Frame::new(0x8b, vec![0xff, 0xff, 0xff, 0xfb, 1]),
            Frame::new(0x8c, vec![0; 7]),
            Frame::new(0x8c, vec![0, 0, 0, 1, 0, 0, 0, 1]),
            Frame::new(0x90, vec![0; 3]),
            Frame::new(0x90, vec![0; 5]),
            Frame::new(0x8d, vec![0; 23]),
            Frame::new(
                0x8d,
                vec![
                    0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
        ] {
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }

        assert!(matches!(
            Request::from_frame(&Frame::new(0x0b, vec![0, 0, 0])),
            Err(Error::BadPayload { .. })
        ));
        assert!(matches!(
            Request::from_frame(&Frame::new(0x0c, vec![0; 7])),
            Err(Error::BadPayload { .. })
        ));
        assert!(matches!(
            Request::from_frame(&Frame::new(0x0d, vec![0])),
            Err(Error::BadPayload { .. })
        ));

        for length in [0, 3, 8] {
            assert!(matches!(
                Request::from_frame(&Frame::new(0x10, vec![0; length])),
                Err(Error::BadPayload { .. })
            ));
        }
    }

    #[test]
    fn bsp_attribute_catalog_has_stable_ids_paths_and_sizes() {
        let expected = [
            (17, "system_clock", "Sys/ClockInfo", 8),
            (18, "fan_mode", "GPIO/FanSpeed", 4),
            (19, "fan_power", "GPIO/FanPower", 4),
            (20, "power_failure_state", "SMC/PowerFailureState", 1),
            (21, "rtc_sram", "RTC/RTC_SRAM", 64),
            (22, "system_error", "SMC/SystemError", 8),
            (23, "drh_reset_support", "CCRH/Summary", 4),
            (24, "wake_timer", "RTC/ONTMR_SET", 4),
            (25, "wake_timer_enabled", "RTC/ONTMR_EN", 4),
            (26, "woke_by_timer", "RTC/PONTMR_DTCT", 4),
            (27, "off_timer", "RTC/OFFTMR_SET", 4),
            (28, "off_timer_enabled", "RTC/OFFTMR_EN", 4),
            (29, "ddr_counters", "ddrperf/ctr_val", 64),
        ];

        assert_eq!(BspAttribute::ALL.len(), 29);

        for (id, name, entity, size) in expected {
            let attribute = BspAttribute::from_name(name).unwrap();

            assert_eq!(
                (
                    attribute.id(),
                    attribute.name(),
                    attribute.entity(),
                    attribute.size()
                ),
                (id, name, entity, size)
            );
            assert_eq!(BspAttribute::from_name(entity), Some(attribute));
        }
    }

    #[test]
    fn request_wire_format() {
        assert_eq!(
            Request::ReadMemory {
                address: 0x80,
                length: 4
            }
            .to_frame()
            .payload,
            [0, 0, 0, 0x80, 0, 0, 0, 4]
        );

        assert_eq!(Request::Hello.to_frame().kind, 0x01);
        assert_eq!(Request::CrashReport.to_frame().kind, 0x03);
        assert_eq!(Request::Restart.to_frame().kind, 0x04);
        assert_eq!(Request::PowerOff.to_frame(), Frame::new(0x0e, vec![]));
        assert_eq!(
            Request::ListSd {
                path: "/vol/external01".into(),
                offset: 0
            }
            .to_frame(),
            Frame::new(
                0x09,
                [vec![0, 0, 0, 0, 0, 16, 15], b"/vol/external01".to_vec()].concat()
            )
        );

        assert_eq!(
            Request::ReadSd {
                path: "/vol/external01/a".into(),
                offset: 0x20,
                length: 4
            }
            .to_frame(),
            Frame::new(
                0x0a,
                [
                    vec![0, 0, 0, 0x20, 0, 0, 0, 4, 17],
                    b"/vol/external01/a".to_vec()
                ]
                .concat()
            )
        );
    }

    #[test]
    fn sd_write_request_wire_format() {
        assert_eq!(
            Request::WriteSd {
                path: "/vol/external01/a".into(),
                offset: 0x20,
                data: vec![9, 8, 7]
            }
            .to_frame(),
            Frame::new(
                0x13,
                [
                    vec![0, 0, 0, 0x20, 0, 0, 0, 3, 17],
                    b"/vol/external01/a".to_vec(),
                    vec![9, 8, 7]
                ]
                .concat()
            )
        );
        assert_eq!(
            Request::RemoveSd {
                path: "/vol/external01/a".into()
            }
            .to_frame(),
            Frame::new(0x14, [vec![17], b"/vol/external01/a".to_vec()].concat())
        );
        assert_eq!(
            Request::RenameSd {
                from: "/vol/external01/a".into(),
                to: "/vol/external01/b".into()
            }
            .to_frame(),
            Frame::new(
                0x15,
                [
                    vec![17],
                    b"/vol/external01/a".to_vec(),
                    vec![17],
                    b"/vol/external01/b".to_vec()
                ]
                .concat()
            )
        );
        assert_eq!(
            Request::MakeSdDirectory {
                path: "/vol/external01/d".into()
            }
            .to_frame(),
            Frame::new(0x16, [vec![17], b"/vol/external01/d".to_vec()].concat())
        );
    }

    #[test]
    fn sd_change_reply_wire_format() {
        assert_eq!(
            Message::SdWrite(SdWrite::Written { size: 0x1_0003 }).to_frame(),
            Frame::new(0x93, vec![0, 0, 0, 0, 0, 1, 0, 3])
        );
        assert_eq!(
            Message::SdWrite(SdWrite::Refused).to_frame(),
            Frame::new(0x93, vec![0, 0, 0, 1, 0, 0, 0, 0])
        );
        assert_eq!(
            Message::SdWrite(SdWrite::Failed(0xffff_fff0)).to_frame(),
            Frame::new(0x93, vec![0xff, 0xff, 0xff, 0xf0, 0, 0, 0, 0])
        );
        assert_eq!(
            Message::SdRemove(SdStatus::Done).to_frame(),
            Frame::new(0x94, vec![0, 0, 0, 0])
        );
        assert_eq!(
            Message::SdRename(SdStatus::Refused).to_frame(),
            Frame::new(0x95, vec![0, 0, 0, 1])
        );
        assert_eq!(
            Message::SdMakeDirectory(SdStatus::Failed(7)).to_frame(),
            Frame::new(0x96, vec![0, 0, 0, 7])
        );
    }

    #[test]
    fn reply_wire_format() {
        assert_eq!(
            Message::Hello {
                version: 1,
                name: "ab".into()
            }
            .to_frame(),
            Frame::new(0x81, vec![0, 1, 0, 0, b'a', b'b'])
        );

        assert_eq!(
            Message::ReadMemory(MemoryRead::Data(vec![9])).to_frame(),
            Frame::new(0x82, vec![0, 0, 0, 0, 9])
        );
        assert_eq!(
            Message::ReadMemory(MemoryRead::Refused).to_frame(),
            Frame::new(0x82, vec![0, 0, 0, 1])
        );
        assert_eq!(
            Message::Crash { number: 3 }.to_frame(),
            Frame::new(0xC1, vec![0, 0, 0, 3])
        );
        assert_eq!(
            Message::Error(ErrorCode::BadHeader).to_frame(),
            Frame::new(0xFF, vec![0, 0, 0, 3])
        );
        assert_eq!(Message::PoweringOff.to_frame(), Frame::new(0x8e, vec![]));
        assert_eq!(
            Message::SdList(SdList::Entries {
                next_offset: Some(16),
                entries: vec![SdEntry {
                    name: "apps".into(),
                    size: 0,
                    directory: true
                }]
            })
            .to_frame(),
            Frame::new(
                0x89,
                [
                    vec![
                        0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 4
                    ],
                    b"apps".to_vec()
                ]
                .concat()
            )
        );

        assert_eq!(
            Message::SdRead(SdRead::Data {
                size: 3,
                bytes: vec![1, 2, 3]
            })
            .to_frame(),
            Frame::new(0x8a, vec![0, 0, 0, 0, 0, 0, 0, 3, 1, 2, 3])
        );
    }

    #[test]
    fn requests_with_a_wrong_payload_are_rejected() {
        for frame in [
            Frame::new(kind::HELLO, vec![0]),
            Frame::new(kind::READ_MEMORY, vec![0; 7]),
            Frame::new(kind::READ_MEMORY, vec![0; 9]),
            Frame::new(kind::CRASH_REPORT, vec![0]),
            Frame::new(kind::RESTART, vec![0, 0]),
            Frame::new(kind::POWER_OFF, vec![0]),
            Frame::new(kind::WRITE_SD, vec![0; 8]),
            Frame::new(kind::WRITE_SD, vec![0, 0, 0, 0, 0, 0, 0, 1, 1, b'a']),
            Frame::new(kind::WRITE_SD, vec![0, 0, 0, 0, 0, 0, 0, 0, 1, b'a', 0]),
            Frame::new(kind::WRITE_SD, vec![0, 0, 0, 0, 0, 0, 0, 0, 2, b'a']),
            Frame::new(
                kind::WRITE_SD,
                [vec![0, 0, 0, 0, 0, 1, 0, 1, 1, b'a'], vec![0; 0x10001]].concat(),
            ),
            Frame::new(kind::REMOVE_SD, Vec::new()),
            Frame::new(kind::REMOVE_SD, vec![1, b'a', 0]),
            Frame::new(kind::REMOVE_SD, vec![2, b'a']),
            Frame::new(kind::RENAME_SD, vec![1, b'a']),
            Frame::new(kind::RENAME_SD, vec![1, b'a', 1, b'b', 0]),
            Frame::new(kind::MAKE_SD_DIRECTORY, vec![1, 0xff]),
        ] {
            assert!(
                matches!(Request::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn unknown_types_are_rejected() {
        let frame = Frame::new(0x55, Vec::new());

        assert!(matches!(
            Request::from_frame(&frame),
            Err(Error::UnknownType(0x55))
        ));
        assert!(matches!(
            Message::from_frame(&frame),
            Err(Error::UnknownType(0x55))
        ));
        let reply_as_request = Frame::new(kind::HELLO_REPLY, Vec::new());

        assert!(matches!(
            Request::from_frame(&reply_as_request),
            Err(Error::UnknownType(0x81))
        ));
    }

    #[test]
    fn replies_with_a_wrong_payload_are_rejected() {
        for frame in [
            Frame::new(kind::HELLO_REPLY, vec![0, 1, 0]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0, 1, 7]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0, 2]),
            Frame::new(kind::CRASH_REPORT_REPLY, vec![0, 0, 1]),
            Frame::new(kind::RESTART_REPLY, vec![1]),
            Frame::new(kind::CRASH, vec![0; 3]),
            Frame::new(kind::CRASH, vec![0; 5]),
            Frame::new(kind::ERROR, Vec::new()),
            Frame::new(kind::POWERING_OFF_REPLY, vec![1]),
            Frame::new(kind::LIST_SD_REPLY, vec![0; 11]),
            Frame::new(
                kind::LIST_SD_REPLY,
                [
                    vec![0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 17],
                    vec![0; 153],
                ]
                .concat(),
            ),
            Frame::new(
                kind::LIST_SD_REPLY,
                [
                    vec![0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 1],
                    vec![0; 9],
                ]
                .concat(),
            ),
            Frame::new(kind::READ_SD_REPLY, vec![0, 0, 0, 1, 7]),
            Frame::new(kind::WRITE_SD_REPLY, vec![0; 4]),
            Frame::new(kind::WRITE_SD_REPLY, vec![0; 9]),
            Frame::new(kind::WRITE_SD_REPLY, vec![0, 0, 0, 1, 0, 0, 0, 1]),
            Frame::new(kind::WRITE_SD_REPLY, vec![0, 0, 0, 5, 0, 0, 0, 1]),
            Frame::new(kind::REMOVE_SD_REPLY, vec![0; 3]),
            Frame::new(kind::RENAME_SD_REPLY, vec![0; 8]),
            Frame::new(kind::MAKE_SD_DIRECTORY_REPLY, Vec::new()),
        ] {
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn crash_text_that_is_not_utf8_is_replaced() {
        let frame = Frame::new(kind::CRASH_REPORT_REPLY, vec![0, 0, 0, 1, b'a', 0xff, b'b']);

        assert_eq!(
            Message::from_frame(&frame).unwrap(),
            Message::CrashReport {
                number: 1,
                text: "a\u{fffd}b".into()
            }
        );
    }

    #[test]
    fn error_codes_keep_unknown_values() {
        assert_eq!(ErrorCode::from_u32(1), ErrorCode::UnknownType);
        assert_eq!(ErrorCode::from_u32(42), ErrorCode::Other(42));
        assert_eq!(ErrorCode::Other(42).to_u32(), 42);
    }

    #[test]
    fn write_and_thread_requests_round_trip_and_have_a_wire_format() {
        let write = Request::WriteMemory {
            address: 0x5009_8d28,
            bytes: vec![0xd1, 0xe0, 0xd1, 0xe0, 1, 2, 3, 4],
        };

        request_round_trip(write.clone());

        assert_eq!(
            write.to_frame(),
            Frame::new(
                0x11,
                vec![
                    0x50, 0x09, 0x8d, 0x28, 0, 0, 0, 8, 0xd1, 0xe0, 0xd1, 0xe0, 1, 2, 3, 4
                ]
            )
        );
        request_round_trip(Request::DisplayTrace { arm: true });
        request_round_trip(Request::DisplayTrace { arm: false });
        assert_eq!(
            Request::DisplayTrace { arm: true }.to_frame(),
            Frame::new(0x17, vec![0, 0, 0, 1])
        );
        let scan = Request::FindThreads {
            start: 0x5000_0000,
            end: 0x5400_0000,
            max: 256,
        };

        request_round_trip(scan.clone());

        assert_eq!(
            scan.to_frame(),
            Frame::new(0x12, vec![0x50, 0, 0, 0, 0x54, 0, 0, 0, 0, 0, 1, 0])
        );
    }

    #[test]
    fn write_and_thread_requests_with_a_wrong_payload_are_rejected() {
        for frame in [
            Frame::new(kind::WRITE_MEMORY, vec![0; 7]),
            Frame::new(kind::WRITE_MEMORY, vec![0, 0, 0, 0, 0, 0, 0, 4, 1, 2, 3]),
            Frame::new(
                kind::WRITE_MEMORY,
                vec![0, 0, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4, 5],
            ),
            Frame::new(kind::FIND_THREADS, vec![0; 11]),
            Frame::new(kind::FIND_THREADS, vec![0; 13]),
            Frame::new(kind::DISPLAY_TRACE, vec![0; 3]),
        ] {
            assert!(
                matches!(Request::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn write_and_thread_replies_round_trip_and_have_a_wire_format() {
        let written = Message::WriteMemory(WriteResult::Written(vec![0xd1, 0xe0, 0xd1, 0xe0]));
        message_round_trip(written.clone());

        assert_eq!(
            written.to_frame(),
            Frame::new(0x91, vec![0, 0, 0, 0, 0xd1, 0xe0, 0xd1, 0xe0])
        );
        message_round_trip(Message::WriteMemory(WriteResult::Refused));

        assert_eq!(
            Message::WriteMemory(WriteResult::Refused).to_frame(),
            Frame::new(0x91, vec![0, 0, 0, 1])
        );
        let found = Message::FindThreads(ThreadScan::Found {
            next: 0x5400_0000,
            threads: vec![0x5000_1000, 0x5300_0000],
        });

        message_round_trip(found.clone());

        assert_eq!(
            found.to_frame(),
            Frame::new(
                0x92,
                vec![
                    0, 0, 0, 0, 0x54, 0, 0, 0, 0, 0, 0, 2, 0x50, 0, 0x10, 0, 0x53, 0, 0, 0
                ]
            )
        );
        message_round_trip(Message::FindThreads(ThreadScan::Found {
            next: 0x9000_0000,
            threads: Vec::new(),
        }));

        message_round_trip(Message::FindThreads(ThreadScan::Refused));
        message_round_trip(Message::DisplayTrace(DisplayTrace {
            revision_before: 4,
            revision_after: 4,
            records: vec![TraceRecord {
                step: 3,
                ring_offset: 0x1234,
                heads: [
                    [1, 0x0010_0002, 0, 0xf400_0000, 1280, 1280 << 16 | 720],
                    [0; 6],
                ],
                line: "***PPC FAST CYCLE***".into(),
            }],
        }));
        message_round_trip(Message::DisplayTrace(DisplayTrace {
            revision_before: 5,
            revision_after: 6,
            records: Vec::new(),
        }));

        assert_eq!(
            Message::FindThreads(ThreadScan::Refused).to_frame(),
            Frame::new(0x92, vec![0, 0, 0, 1])
        );
    }

    #[test]
    fn a_refused_thread_scan_may_carry_an_empty_header() {
        let frame = Frame::new(
            kind::FIND_THREADS_REPLY,
            vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        );

        assert_eq!(
            Message::from_frame(&frame).unwrap(),
            Message::FindThreads(ThreadScan::Refused)
        );
    }

    #[test]
    fn write_and_thread_replies_with_a_wrong_payload_are_rejected() {
        let mut too_many = vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1];
        too_many.extend(vec![0; 4 * 257]);

        for frame in [
            Frame::new(kind::WRITE_MEMORY_REPLY, vec![0, 0, 0]),
            Frame::new(kind::WRITE_MEMORY_REPLY, vec![0, 0, 0, 1, 7]),
            Frame::new(kind::WRITE_MEMORY_REPLY, vec![0, 0, 0, 2]),
            Frame::new(kind::FIND_THREADS_REPLY, vec![0, 0, 0]),
            Frame::new(kind::FIND_THREADS_REPLY, vec![0, 0, 0, 0, 0, 0, 0, 0]),
            // A trace without its closing revision, and one record short of its count
            Frame::new(kind::DISPLAY_TRACE_REPLY, vec![0; 8]),
            Frame::new(
                kind::DISPLAY_TRACE_REPLY,
                vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0],
            ),
            // Count 1 without its address, count 0 with one
            Frame::new(
                kind::FIND_THREADS_REPLY,
                vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
            ),
            Frame::new(
                kind::FIND_THREADS_REPLY,
                vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4],
            ),
            Frame::new(kind::FIND_THREADS_REPLY, too_many),
            Frame::new(kind::FIND_THREADS_REPLY, vec![0, 0, 0, 1, 7]),
            Frame::new(
                kind::FIND_THREADS_REPLY,
                vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1],
            ),
            Frame::new(kind::FIND_THREADS_REPLY, vec![0, 0, 0, 2]),
        ] {
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn drc_wlan_settings_fields_and_debug_without_key() {
        let mut bytes = [0; DrcWlanSettings::SIZE];
        bytes[11] = 36;
        bytes[13] = 4;
        bytes[14] = 3;
        bytes[15..31].copy_from_slice(b"WiiU182a7bcc45b9");
        bytes[47] = 16;
        bytes[48..112].copy_from_slice(&[b'a'; 64]);
        bytes[112] = 64;
        let settings = DrcWlanSettings { bytes };
        assert_eq!(settings.channel(), 36);
        assert_eq!(settings.authentication_method(), 4);
        assert_eq!(settings.encryption_method(), 3);
        assert_eq!(settings.network_name(), Some(&b"WiiU182a7bcc45b9"[..]));
        assert_eq!(settings.network_key(), Some(&[b'a'; 64][..]));
        let debug = format!("{settings:?}");
        assert!(
            debug.contains("WiiU182a7bcc45b9") && !debug.contains("aaaa"),
            "{debug}"
        );

        bytes[47] = 33;
        bytes[112] = 65;
        let settings = DrcWlanSettings { bytes };
        assert_eq!(settings.network_name(), None);
        assert_eq!(settings.network_key(), None);
        assert!(!format!("{settings:?}").contains("aaaa"));
    }
}
