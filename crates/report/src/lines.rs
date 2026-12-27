//! The syslog text as lines. The kernel's report is cut at \r and \n, and a line also ends where the
//! next uptime prefix (`00;00;57;992: `) begins.

/// Most syslog lines start with the uptime, like `00;00;55;914: `
const UPTIME_LENGTH: usize = 13;

pub struct Line<'a> {
    /// The original `hh;mm;ss;mmm` or `hh:mm:ss:mmm` prefix
    pub uptime: Option<&'a str>,
    /// Without the prefix
    pub text: &'a str,
}

fn is_uptime(bytes: &[u8]) -> bool {
    bytes.len() >= UPTIME_LENGTH
        && [0, 1, 3, 4, 6, 7, 9, 10, 11]
            .iter()
            .all(|&i| bytes[i].is_ascii_digit())
        && [2, 5, 8].iter().all(|&i| matches!(bytes[i], b';' | b':'))
        && bytes[12] == b':'
}

fn split_at_prefixes(segment: &str) -> Vec<&str> {
    let bytes = segment.as_bytes();
    let mut starts: Vec<usize> = (1..bytes.len())
        .filter(|&i| is_uptime(&bytes[i..]))
        .collect();
    starts.insert(0, 0);
    starts.push(bytes.len());
    starts.windows(2).map(|w| &segment[w[0]..w[1]]).collect()
}

fn strip_uptime(piece: &str) -> Line<'_> {
    if !is_uptime(piece.as_bytes()) {
        return Line {
            uptime: None,
            text: piece,
        };
    }

    let skip = if piece.as_bytes().get(UPTIME_LENGTH) == Some(&b' ') {
        UPTIME_LENGTH + 1
    } else {
        UPTIME_LENGTH
    };

    Line {
        uptime: Some(&piece[..UPTIME_LENGTH - 1]),
        text: &piece[skip..],
    }
}

pub fn split(text: &str) -> Vec<Line<'_>> {
    text.split(['\r', '\n'])
        .filter(|segment| !segment.is_empty())
        .flat_map(split_at_prefixes)
        .map(strip_uptime)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<String> {
        split(text).iter().map(|l| l.text.to_string()).collect()
    }

    #[test]
    fn lines_end_at_carriage_returns_and_newlines() {
        assert_eq!(texts("a\r\nb\n\n\rc"), ["a", "b", "c"]);
    }

    #[test]
    fn a_prefix_is_removed_and_kept_as_uptime() {
        let lines = split("00;01;03;109: hello\n00:01:03:314: COS");
        assert_eq!(lines[0].uptime, Some("00;01;03;109"));
        assert_eq!(lines[1].uptime, Some("00:01:03:314"));
        assert_eq!(lines[0].text, "hello");
        assert_eq!(lines[1].text, "COS");
    }

    #[test]
    fn a_line_without_a_prefix_has_no_uptime() {
        let lines = split("Core1: Instruction at 0x0C000284");
        assert_eq!(lines[0].uptime, None);
        assert_eq!(lines[0].text, "Core1: Instruction at 0x0C000284");
    }

    #[test]
    fn a_prefix_in_the_middle_starts_a_line() {
        assert_eq!(
            texts("first00;00;57;992: second 12:34 x00;00;58;001: "),
            ["first", "second 12:34 x", ""]
        );
    }

    #[test]
    fn a_prefix_alone_leaves_an_empty_line() {
        let lines = split("00;01;03;109: \nnext");
        assert_eq!(lines[0].text, "");
        assert_eq!(lines[0].uptime, Some("00;01;03;109"));
        assert_eq!(lines[1].text, "next");
    }

    #[test]
    fn text_that_only_looks_like_a_prefix_stays() {
        assert_eq!(texts("12-34-56-789: no"), ["12-34-56-789: no"]);
        assert_eq!(texts("1:2:3 short"), ["1:2:3 short"]);
    }
}
