const BYTES_PER_LINE: usize = 16;

/// Lines of address, hexadecimal bytes and printable characters
pub fn hex_dump(address: u32, bytes: &[u8]) -> String {
    let mut text = String::new();

    for (index, line) in bytes.chunks(BYTES_PER_LINE).enumerate() {
        let line_address = u64::from(address) + (index * BYTES_PER_LINE) as u64;
        text.push_str(&format!("{line_address:08x} "));
        for column in 0..BYTES_PER_LINE {
            if column % 8 == 0 {
                text.push(' ');
            }
            match line.get(column) {
                Some(byte) => text.push_str(&format!("{byte:02x} ")),
                None => text.push_str("   "),
            }
        }
        text.push_str(" |");
        text.extend(line.iter().map(|&byte| printable(byte)));
        text.push_str("|\n");
    }

    text
}

fn printable(byte: u8) -> char {
    if byte.is_ascii_graphic() || byte == b' ' {
        byte as char
    } else {
        '.'
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_line() {
        let bytes: Vec<u8> = (0x41..0x51).collect();
        assert_eq!(
            hex_dump(0x5050_7d00, &bytes),
            "50507d00  41 42 43 44 45 46 47 48  49 4a 4b 4c 4d 4e 4f 50  |ABCDEFGHIJKLMNOP|\n"
        );
    }

    #[test]
    fn short_last_line_is_padded() {
        let bytes: Vec<u8> = (0..20).collect();
        let dump = hex_dump(0x10, &bytes);
        let lines: Vec<&str> = dump.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[1].starts_with("00000020  10 11 12 13 "));
        assert!(lines[1].ends_with("|....|"));
        assert_eq!(lines[0].find('|'), lines[1].find('|'));
    }

    #[test]
    fn unprintable_bytes_are_dots() {
        let dump = hex_dump(0, &[0, 0x1f, 0x20, 0x7e, 0x7f, 0xff]);
        assert!(dump.trim_end().ends_with("|.. ~..|"));
    }

    #[test]
    fn nothing_prints_nothing() {
        assert_eq!(hex_dump(0, &[]), "");
    }

    #[test]
    fn addresses_pass_four_gigabytes_without_overflow() {
        let dump = hex_dump(0xffff_fff0, &[0; 32]);
        assert!(dump.lines().nth(1).unwrap().starts_with("100000000 "));
    }
}
