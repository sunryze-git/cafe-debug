//! Port of agent/demangle.c: readable names for Itanium and CodeWarrior C++ symbols, no allocation.
#![no_std]
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

const MAX_COMPONENTS: usize = 8;

#[derive(Clone, Copy, Default)]
struct Component {
    start: usize,
    length: usize,
    destructor: bool,
}

struct Output<'a> {
    data: &'a mut [u8],
    length: usize,
    overflow: bool,
}

impl Output<'_> {
    fn put(&mut self, text: &[u8]) {
        for &byte in text {
            if self.length + 1 >= self.data.len() {
                self.overflow = true;
                return;
            }
            self.data[self.length] = byte;
            self.length += 1;
        }
    }

    fn put_qualified(&mut self, name: &Name, components: &[Component]) {
        for (i, c) in components.iter().enumerate() {
            if i != 0 {
                self.put(b"::");
            }
            if c.destructor {
                self.put(b"~");
            }
            self.put(&name.0[c.start..c.start + c.length]);
        }
    }
}

/// The symbol without its terminator; reads past the end give NUL like the C string did.
struct Name<'a>(&'a [u8]);

impl Name<'_> {
    fn at(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }

    /// "<length><name>"
    fn read_component(&self, p: &mut usize) -> Option<Component> {
        if !self.at(*p).is_ascii_digit() {
            return None;
        }

        let mut length = 0;

        while self.at(*p).is_ascii_digit() && length < 1000 {
            length = length * 10 + (self.at(*p) - b'0') as usize;
            *p += 1;
        }

        if length == 0 || *p + length > self.0.len() {
            return None;
        }

        let component = Component {
            start: *p,
            length,
            destructor: false,
        };
        *p += length;
        Some(component)
    }

    /// _Z<length><name> and _ZN[K][V][r]<length><name>...[C1|D0]...E. Templates, substitutions and
    /// operators end the decoded part.
    fn itanium(&self, out: &mut Output) -> bool {
        let mut p = 2;
        let mut components = [Component::default(); MAX_COMPONENTS];
        let mut count = 0;

        if self.at(p) == b'L' {
            p += 1;
        }

        if self.at(p) != b'N' {
            match self.read_component(&mut p) {
                Some(c) => components[0] = c,
                None => return false,
            }
            out.put_qualified(self, &components[..1]);
            return true;
        }

        p += 1;

        while matches!(self.at(p), b'K' | b'V' | b'r') {
            p += 1;
        }

        while self.at(p) != 0 && self.at(p) != b'E' && count < MAX_COMPONENTS {
            if self.at(p).is_ascii_digit() {
                match self.read_component(&mut p) {
                    Some(c) => components[count] = c,
                    None => break,
                }
            } else if count != 0 && self.at(p) == b'C' && (b'1'..=b'3').contains(&self.at(p + 1)) {
                components[count] = components[count - 1];
                p += 2;
            } else if count != 0 && self.at(p) == b'D' && (b'0'..=b'2').contains(&self.at(p + 1)) {
                components[count] = components[count - 1];
                components[count].destructor = true;
                p += 2;
            } else {
                break;
            }
            count += 1;
        }

        if count == 0 {
            return false;
        }

        out.put_qualified(self, &components[..count]);
        true
    }

    /// name__<length><Class>[C][S]F..., name__Q<count><length><a><length><b>[C][S]F... and name__F...
    fn codewarrior(&self, out: &mut Output) -> bool {
        let mut separator = 0;
        let mut i = 1;

        while self.at(i) != 0 && separator == 0 {
            let next = self.at(i + 2);
            if self.at(i) == b'_'
                && self.at(i + 1) == b'_'
                && (next.is_ascii_digit() || next == b'Q' || next == b'F')
            {
                separator = i;
            }
            i += 1;
        }

        if separator == 0 {
            return false;
        }

        let mut components = [Component::default(); MAX_COMPONENTS + 1];
        let mut count = 0;
        let mut p = separator + 2;

        if self.at(p).is_ascii_digit() {
            match self.read_component(&mut p) {
                Some(c) => components[count] = c,
                None => return false,
            }
            count += 1;
        } else if self.at(p) == b'Q' {
            let digit = self.at(p + 1);
            let classes = digit.wrapping_sub(b'0') as usize;
            if !digit.is_ascii_digit() || classes == 0 || classes > MAX_COMPONENTS {
                return false;
            }
            p += 2;
            for _ in 0..classes {
                match self.read_component(&mut p) {
                    Some(c) => components[count] = c,
                    None => return false,
                }
                count += 1;
            }
        }

        while matches!(self.at(p), b'C' | b'S') {
            p += 1;
        }

        if self.at(p) != b'F' {
            return false;
        }

        let mut function = Component {
            start: 0,
            length: separator,
            destructor: false,
        };
        let constructor = &self.0[..separator.min(self.0.len())] == b"__ct";
        let destructor = &self.0[..separator.min(self.0.len())] == b"__dt";

        if (constructor || destructor) && count != 0 {
            function = components[count - 1];
            function.destructor = destructor;
        }

        components[count] = function;
        count += 1;
        out.put_qualified(self, &components[..count]);
        true
    }
}

/// Writes the readable form of `name` to `out`, or `name` itself when it is not a mangled name or
/// only partly understood in an unexpected way. Output is always terminated.
///
/// # Safety
/// `name` is a NUL-terminated string, `out` has `capacity` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn rust_demangle(name: *const u8, out: *mut u8, capacity: u32) {
    if capacity == 0 {
        return;
    }

    let mut length = 0;

    while *name.add(length) != 0 {
        length += 1;
    }

    let name = Name(core::slice::from_raw_parts(name, length));

    let mut output = Output {
        data: core::slice::from_raw_parts_mut(out, capacity as usize),
        length: 0,
        overflow: false,
    };

    let decoded = if name.0.starts_with(b"_Z") {
        name.itanium(&mut output)
    } else {
        name.codewarrior(&mut output)
    };

    if !decoded || output.overflow {
        output.length = 0;
        output.put(name.0);
    }

    let end = output.length.min(capacity as usize - 1);
    output.data[end] = 0;
}
