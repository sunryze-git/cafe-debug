//! Source lines for the frames of a program, from its ELF file

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use addr2line::Loader;
use object::{Object, ObjectSymbol, SymbolKind};

use crate::report::{Frame, Report};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    pub file: String,
    pub line: u32,
}

impl fmt::Display for SourceLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// The symbols and line table of a program's ELF
pub struct Symbols {
    lines: Loader,
    functions: HashMap<String, u64>,
}

impl Symbols {
    pub fn load(path: &Path) -> Result<Symbols, String> {
        let describe = |error: &dyn fmt::Display| format!("{}: {error}", path.display());
        let data = fs::read(path).map_err(|error| describe(&error))?;
        let file = object::File::parse(data.as_slice()).map_err(|error| describe(&error))?;
        let mut functions = HashMap::new();

        for symbol in file.symbols().chain(file.dynamic_symbols()) {
            if symbol.kind() == SymbolKind::Text
                && let Ok(name) = symbol.name()
            {
                functions
                    .entry(name.to_string())
                    .or_insert(symbol.address());
            }
        }

        let lines = Loader::new(path).map_err(|error| describe(&error))?;
        Ok(Symbols { lines, functions })
    }

    /// The source line of a frame of this program, when the ELF has its function and DWARF line
    /// information. A frame that is not the crash site holds the address a call returns to, so the
    /// line is looked up at the call before it.
    pub fn locate(&self, frame: &Frame, crash_site: bool) -> Option<SourceLine> {
        if frame.system {
            return None;
        }

        let address = self.functions.get(&frame.symbol)? + u64::from(frame.offset?);
        let probe = if crash_site { address } else { address - 1 };
        let location = self.lines.find_location(probe).ok()??;
        Some(SourceLine {
            file: location.file?.to_string(),
            line: location.line?,
        })
    }

    /// One entry per frame of the report; the first frame is the crash site when the report has one
    pub fn locate_all(&self, report: &Report) -> Vec<Option<SourceLine>> {
        report
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| self.locate(frame, index == 0 && report.crash.is_some()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub extern "C" fn symbolization_probe() -> u32 {
        std::hint::black_box(line!() - 1)
    }

    fn frame(symbol: &str, offset: Option<u32>, system: bool) -> Frame {
        Frame {
            address: 0,
            function: symbol.to_string(),
            symbol: symbol.to_string(),
            module: "safe".to_string(),
            offset,
            system,
        }
    }

    fn own_symbols() -> Symbols {
        Symbols::load(&std::env::current_exe().unwrap()).unwrap()
    }

    #[test]
    fn a_function_and_offset_give_the_source_line() {
        let symbols = own_symbols();
        let declared_at = symbolization_probe();
        let found = symbols
            .locate(&frame("symbolization_probe", Some(0), false), true)
            .unwrap();
        assert!(found.file.ends_with("symbols.rs"), "{found}");
        assert_eq!(found.line, declared_at);
        assert!(
            found
                .to_string()
                .ends_with(&format!("symbols.rs:{declared_at}"))
        );
    }

    #[test]
    fn a_return_address_is_looked_up_at_the_call_before_it() {
        let symbols = own_symbols();
        let found = symbols
            .locate(&frame("symbolization_probe", Some(4), false), false)
            .unwrap();
        assert!(found.file.ends_with("symbols.rs"), "{found}");
    }

    #[test]
    fn frames_without_a_symbol_in_the_file_are_not_located() {
        let symbols = own_symbols();

        assert_eq!(
            symbols.locate(&frame("symbolization_probe", Some(0), true), true),
            None
        );
        assert_eq!(
            symbols.locate(&frame("no_such_function", Some(0), false), true),
            None
        );
        assert_eq!(
            symbols.locate(&frame("symbolization_probe", None, false), true),
            None
        );
    }

    #[test]
    fn a_file_that_is_not_an_elf_is_an_error() {
        let path = std::env::temp_dir().join("report-symbols-not-an-elf");
        fs::write(&path, b"not an elf").unwrap();
        let error = Symbols::load(&path).err().unwrap();
        fs::remove_file(&path).unwrap();
        assert!(error.contains("report-symbols-not-an-elf"), "{error}");
        assert!(Symbols::load(Path::new("/nonexistent/program.elf")).is_err());
    }
}
