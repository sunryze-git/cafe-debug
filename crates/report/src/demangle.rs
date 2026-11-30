//! Readable names for C++ symbols mangled by the Itanium ABI or by CodeWarrior, as the crash screen
//! (`console/agent/demangle.c`) writes them.

const MAX_COMPONENTS: usize = 8;

#[derive(Clone, Copy)]
struct Component<'a> {
    text: &'a str,
    destructor: bool,
}

/// The readable form of `name`, or `name` itself when it is not a mangled name or not understood
pub fn demangle(name: &str) -> String {
    let decoded = if name.starts_with("_Z") {
        itanium(name)
    } else {
        codewarrior(name)
    };
    decoded.unwrap_or_else(|| name.to_string())
}

fn qualified(components: &[Component]) -> String {
    let parts: Vec<String> = components
        .iter()
        .map(|component| {
            let tilde = if component.destructor { "~" } else { "" };
            format!("{tilde}{}", component.text)
        })
        .collect();
    parts.join("::")
}

/// `<length><name>`, advancing `position` past it
fn component<'a>(name: &'a str, position: &mut usize) -> Option<Component<'a>> {
    let bytes = name.as_bytes();
    let mut length = 0;
    let mut at = *position;
    while at < bytes.len() && bytes[at].is_ascii_digit() && length < 1000 {
        length = length * 10 + usize::from(bytes[at] - b'0');
        at += 1;
    }

    if at == *position || length == 0 {
        return None;
    }

    let text = name.get(at..at + length)?;
    if text.contains('\0') {
        return None;
    }

    *position = at + length;
    Some(Component {
        text,
        destructor: false,
    })
}

/// `_Z<length><name>` and `_ZN[K][V][r]<length><name>...[C1|D0]...E`. Templates, substitutions and
/// operators end the decoded part.
fn itanium(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut position = 2;
    if bytes.get(position) == Some(&b'L') {
        position += 1;
    }

    if bytes.get(position) != Some(&b'N') {
        return Some(qualified(&[component(name, &mut position)?]));
    }

    position += 1;

    while matches!(bytes.get(position), Some(b'K' | b'V' | b'r')) {
        position += 1;
    }

    let mut components: Vec<Component> = Vec::new();
    while components.len() < MAX_COMPONENTS {
        let (Some(&first), second) = (bytes.get(position), bytes.get(position + 1)) else {
            break;
        };

        let previous = components.last().copied();

        if first.is_ascii_digit() {
            let Some(next) = component(name, &mut position) else {
                break;
            };

            components.push(next);
        } else if let (b'C', Some(b'1'..=b'3'), Some(previous)) = (first, second, previous) {
            components.push(previous);
            position += 2;
        } else if let (b'D', Some(b'0'..=b'2'), Some(previous)) = (first, second, previous) {
            components.push(Component {
                destructor: true,
                ..previous
            });

            position += 2;
        } else {
            break;
        }
    }

    (!components.is_empty()).then(|| qualified(&components))
}

/// `name__<length><Class>[C][S]F...`, `name__Q<count><length><a><length><b>[C][S]F...` and `name__F...`
fn codewarrior(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let separator = (1..bytes.len().saturating_sub(2)).find(|&i| {
        bytes[i] == b'_'
            && bytes[i + 1] == b'_'
            && (bytes[i + 2].is_ascii_digit() || bytes[i + 2] == b'Q' || bytes[i + 2] == b'F')
    })?;

    let mut components: Vec<Component> = Vec::new();
    let mut position = separator + 2;
    if bytes[position].is_ascii_digit() {
        components.push(component(name, &mut position)?);
    } else if bytes[position] == b'Q' {
        let classes = usize::from(
            bytes
                .get(position + 1)?
                .checked_sub(b'0')
                .filter(|&n| n < 10)?,
        );

        if classes == 0 || classes > MAX_COMPONENTS {
            return None;
        }

        position += 2;

        for _ in 0..classes {
            components.push(component(name, &mut position)?);
        }
    }

    while matches!(bytes.get(position), Some(b'C' | b'S')) {
        position += 1;
    }

    if bytes.get(position) != Some(&b'F') {
        return None;
    }

    let mut function = Component {
        text: name.get(..separator)?,
        destructor: false,
    };

    let special = match function.text {
        "__ct" => Some(false),
        "__dt" => Some(true),
        _ => None,
    };

    if let (Some(destructor), Some(class)) = (special, components.last()) {
        function = Component {
            destructor,
            ..*class
        };
    }

    components.push(function);
    Some(qualified(&components))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASES: &[(&str, &str)] = &[
        (
            "_Z27renderer_UploadTextureAtlasjjP9AtlasInfo",
            "renderer_UploadTextureAtlas",
        ),
        ("_ZN3Foo3barEv", "Foo::bar"),
        ("_ZNK3Foo3barEv", "Foo::bar"),
        ("_ZN3Foo3Bar3bazEv", "Foo::Bar::baz"),
        ("_ZN3FooC1Ev", "Foo::Foo"),
        ("_ZN3FooC2Ev", "Foo::Foo"),
        ("_ZN3FooD0Ev", "Foo::~Foo"),
        ("_ZN3FooD2Ev", "Foo::~Foo"),
        ("_ZN3fooIiE3barEv", "foo"),
        ("_ZN3Foo3barIiEEvT_", "Foo::bar"),
        ("_ZSt4cout", "_ZSt4cout"),
        ("_ZN9Container4pushEi", "Container::push"),
        ("_Z99short", "_Z99short"),
        ("_Z", "_Z"),
        ("_ZN", "_ZN"),
        ("_ZN3Foo", "Foo"),
        (
            "update__10GameWindowFPC9WindowRectP6Canvas",
            "GameWindow::update",
        ),
        ("resize__5ImageFRC4SizeP6Canvasb", "Image::resize"),
        ("tick__11SceneObjectFv", "SceneObject::tick"),
        ("start__12WorkerThreadSFiPv", "WorkerThread::start"),
        ("run__8ServicesFLPv", "Services::run"),
        ("__ct__10GameWindowFv", "GameWindow::GameWindow"),
        ("__dt__10GameWindowFv", "GameWindow::~GameWindow"),
        ("get__Q23foo3barCFv", "foo::bar::get"),
        ("name__Fv", "name"),
        ("__ct__FPv", "__ct"),
        ("__wut_fsa_read", "__wut_fsa_read"),
        ("__wut__abort", "__wut__abort"),
        ("__syscall_assert_func", "__syscall_assert_func"),
        ("GX2_OVERLAY_FrameDone", "GX2_OVERLAY_FrameDone"),
        (".text", ".text"),
        ("$TEXT", "$TEXT"),
        ("", ""),
        ("__", "__"),
        ("a__Q0Fv", "a__Q0Fv"),
        ("a__Q9Fv", "a__Q9Fv"),
        ("a__Q2", "a__Q2"),
        ("a__3Foo", "a__3Foo"),
    ];

    #[test]
    fn known_names() {
        for (mangled, readable) in CASES {
            assert_eq!(demangle(mangled), *readable, "{mangled}");
        }
    }

    #[test]
    fn names_that_are_not_ascii_do_not_panic() {
        assert_eq!(demangle("_ZN2F\u{e9}oEv"), "_ZN2F\u{e9}oEv");
        assert_eq!(demangle("\u{e9}__Fv"), "\u{e9}");
    }
}
