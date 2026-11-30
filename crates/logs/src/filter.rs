//! Which entries the log view shows

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use crate::line::{Level, Line, Origin};
use crate::log::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LevelFilter {
    #[default]
    All,
    WarningsAndErrors,
    Errors,
}

impl LevelFilter {
    fn allows(self, level: Level) -> bool {
        match self {
            LevelFilter::All => true,
            LevelFilter::WarningsAndErrors => level >= Level::Warning,
            LevelFilter::Errors => level >= Level::Error,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Origins switched off; one that has not been seen yet is shown
    pub hidden_origins: HashSet<Origin>,
    pub level: LevelFilter,
    pub subsystem: Option<Arc<str>>,
    /// Lowercase
    search: String,
}

impl Filter {
    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, text: &str) {
        self.search = text.trim().to_ascii_lowercase();
    }

    pub fn matches(&self, entry: &Entry) -> bool {
        !self.hidden_origins.contains(&entry.first().origin)
            && self.level.allows(entry.level())
            && self.subsystem.as_ref().is_none_or(|subsystem| {
                entry
                    .lines
                    .iter()
                    .any(|line| line.subsystem.as_ref() == Some(subsystem))
            })
            && (self.search.is_empty()
                || entry
                    .lines
                    .iter()
                    .any(|line| line_matches(line, &self.search)))
    }
}

fn line_matches(line: &Line, needle: &str) -> bool {
    contains_ignore_case(line.origin.tag(), needle)
        || line
            .subsystem
            .as_deref()
            .is_some_and(|subsystem| contains_ignore_case(subsystem, needle))
        || contains_ignore_case(line.message(), needle)
}

fn contains_ignore_case(text: &str, lowercase_needle: &str) -> bool {
    let needle = lowercase_needle.as_bytes();
    needle.is_empty()
        || text
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Where `lowercase_needle` is in `text`, ignoring case, without overlaps
pub fn find_matches(text: &str, lowercase_needle: &str) -> Vec<Range<usize>> {
    let needle = lowercase_needle.as_bytes();
    let mut found = Vec::new();

    if needle.is_empty() {
        return found;
    }

    let bytes = text.as_bytes();
    let mut start = 0;

    while start + needle.len() <= bytes.len() {
        if bytes[start..start + needle.len()].eq_ignore_ascii_case(needle) {
            found.push(start..start + needle.len());
            start += needle.len();
        } else {
            start += 1;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{Parser, Source};
    use crate::time::Time;

    fn entry(raw: &str) -> Entry {
        Entry {
            lines: Parser::new().parse(Source::Syslog, Time::from_seconds(0), raw),
            crash: false,
        }
    }

    #[test]
    fn the_default_filter_shows_everything() {
        assert!(Filter::default().matches(&entry("00;00;01;000: MCP: hello")));
    }

    #[test]
    fn an_origin_can_be_hidden() {
        let mut filter = Filter::default();
        filter.hidden_origins.insert(Origin::Iosu);
        assert!(!filter.matches(&entry("00:00:01:000: MCP: hello")));
        assert!(filter.matches(&entry("00;00;01;000: ProcUI: hello")));
    }

    #[test]
    fn levels_filter_from_the_bottom() {
        let info = entry("00;00;01;000: ProcUI: hello");
        let warning = entry("00;00;01;000: !!WARNING - thing");
        let error = entry("00;00;01;000: Error: thing");

        let filter_at = |level| Filter {
            level,
            ..Filter::default()
        };

        let warnings = filter_at(LevelFilter::WarningsAndErrors);
        assert!(!warnings.matches(&info) && warnings.matches(&warning) && warnings.matches(&error));
        let errors = filter_at(LevelFilter::Errors);
        assert!(!errors.matches(&info) && !errors.matches(&warning) && errors.matches(&error));
    }

    #[test]
    fn a_subsystem_is_matched_exactly() {
        let filter = Filter {
            subsystem: Some("MCP".into()),
            ..Filter::default()
        };

        assert!(filter.matches(&entry("00:00:01:000: MCP: hello")));
        assert!(!filter.matches(&entry("00:00:01:000: MCPX: hello")));
        assert!(!filter.matches(&entry("00:00:01:000: no tag")));
    }

    #[test]
    fn the_search_ignores_case_and_looks_in_tags_and_text() {
        let mut filter = Filter::default();
        filter.set_search("  HeLLo ");
        assert!(filter.matches(&entry("00:00:01:000: MCP: say hello there")));
        assert!(!filter.matches(&entry("00:00:01:000: MCP: goodbye")));
        filter.set_search("iosu");
        assert!(filter.matches(&entry("00:00:01:000: MCP: goodbye")));
        filter.set_search("mcp");
        assert!(filter.matches(&entry("00:00:01:000: MCP: goodbye")));
    }

    #[test]
    fn matches_are_found_without_overlapping() {
        assert_eq!(find_matches("aAaaa", "aa"), [0..2, 2..4]);
        assert_eq!(find_matches("Hello hello", "hello"), [0..5, 6..11]);
        assert!(find_matches("text", "").is_empty());
        assert!(find_matches("ab", "abc").is_empty());
    }
}
