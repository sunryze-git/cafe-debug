//! What a session's JSON files hold

use serde::{Deserialize, Serialize};

use crate::stamp::Stamp;

/// A crash, as `crashes/<n>.json` and the crash list of `session.json` hold it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashRecord {
    /// The number of the crash in its session, from 1; the name of its files
    pub n: u32,
    pub time: Stamp,
    pub title: String,
    pub detail: String,
    pub program: String,
    /// MCP's count of fatal errors over the console's life, when the text has it
    pub lifetime_number: Option<u32>,
    /// The agent's crash number since it started, when the agent's report is what was recorded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_number: Option<u32>,
}

/// A program MCP prepared to launch
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramRecord {
    pub name: String,
    pub time: Stamp,
}

/// `session.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// The name of the session's directory; set when the session is read
    #[serde(skip)]
    pub id: String,
    pub start: Stamp,
    pub end: Stamp,
    pub console: String,
    /// The IOSU uptime of the last line, which tells whether the next lines are of the same boot
    pub last_uptime_ms: Option<u32>,
    pub programs: Vec<ProgramRecord>,
    pub crashes: Vec<CrashRecord>,
}

impl SessionInfo {
    pub fn duration_millis(&self) -> i64 {
        self.end.millis_since(self.start).max(0)
    }

    /// The programs launched, each name once, in the order they first ran
    pub fn program_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();

        for program in &self.programs {
            if !names.contains(&program.name.as_str()) {
                names.push(&program.name);
            }
        }

        names
    }
}

/// A crash of some session
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCrash {
    pub session: String,
    pub record: CrashRecord,
}

impl StoredCrash {
    /// The crashes of the sessions, newest first
    pub fn of_sessions(sessions: &[SessionInfo]) -> Vec<StoredCrash> {
        let mut crashes: Vec<StoredCrash> = sessions
            .iter()
            .flat_map(|session| {
                session.crashes.iter().map(|record| StoredCrash {
                    session: session.id.clone(),
                    record: record.clone(),
                })
            })
            .collect();
        crashes.sort_by_key(|crash| std::cmp::Reverse(crash.record.time));
        crashes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(second: i64) -> Stamp {
        Stamp::from_local((2026, 11, 8), (21, 18, second, 0), 3600)
    }

    fn info() -> SessionInfo {
        SessionInfo {
            id: String::new(),
            start: stamp(1),
            end: stamp(31),
            console: "192.168.1.20".to_string(),
            last_uptime_ms: Some(30_000),
            programs: ["safe.rpx", "celeste.rpx", "safe.rpx"]
                .into_iter()
                .map(|name| ProgramRecord {
                    name: name.to_string(),
                    time: stamp(2),
                })
                .collect(),
            crashes: vec![CrashRecord {
                n: 1,
                time: stamp(20),
                title: "Invalid memory access".to_string(),
                detail: "Address 0x000003a4 (null + 0x3a4)".to_string(),
                program: "celeste.rpx".to_string(),
                lifetime_number: Some(286),
                agent_number: None,
            }],
        }
    }

    #[test]
    fn session_json_has_the_documented_fields() {
        let json: serde_json::Value = serde_json::to_value(info()).unwrap();
        assert_eq!(json["start"], "2026-11-08T21:18:01.000+01:00");
        assert_eq!(json["end"], "2026-11-08T21:18:31.000+01:00");
        assert_eq!(json["console"], "192.168.1.20");
        assert_eq!(json["programs"][1]["name"], "celeste.rpx");
        assert_eq!(json["crashes"][0]["title"], "Invalid memory access");
        assert_eq!(json["crashes"][0]["lifetime_number"], 286);
        assert!(json.get("id").is_none());
        assert!(json["crashes"][0].get("agent_number").is_none());
    }

    #[test]
    fn session_json_reads_back() {
        let text = serde_json::to_string_pretty(&info()).unwrap();
        assert_eq!(serde_json::from_str::<SessionInfo>(&text).unwrap(), info());
    }

    #[test]
    fn a_program_is_listed_once() {
        assert_eq!(info().program_names(), ["safe.rpx", "celeste.rpx"]);
        assert_eq!(info().duration_millis(), 30_000);
    }
}
