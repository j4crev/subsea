pub fn is_register(name: &str) -> bool {
    matches!(name, "sp" | "wsp")
        || name
            .as_bytes()
            .split_first()
            .is_some_and(|(&prefix, index)| {
                matches!(
                    prefix,
                    b'x' | b'w' | b'v' | b'q' | b'd' | b's' | b'h' | b'b'
                ) && parse_index(index).is_some_and(|index| match prefix {
                    b'x' | b'w' => index <= 30,
                    _ => index <= 31,
                })
            })
}

pub(crate) fn is_vector(name: &str) -> bool {
    name.as_bytes()
        .split_first()
        .is_some_and(|(&prefix, index)| {
            matches!(prefix, b'v' | b'q' | b'd' | b's' | b'h' | b'b')
                && parse_index(index).is_some_and(|index| index <= 31)
        })
}

pub(crate) fn family(name: &str) -> Option<String> {
    if matches!(name, "sp" | "wsp") {
        return Some(String::from("sp"));
    }

    let (&prefix, index) = name.as_bytes().split_first()?;
    let index = parse_index(index)?;
    match prefix {
        b'x' | b'w' if index <= 30 => Some(format!("x{index}")),
        b'v' | b'q' | b'd' | b's' | b'h' | b'b' if index <= 31 => Some(format!("v{index}")),
        _ => None,
    }
}

pub(crate) fn integer_width_bits(name: &str) -> Option<u8> {
    match name {
        "sp" => Some(64),
        "wsp" => Some(32),
        _ => name.as_bytes().split_first().and_then(|(&prefix, index)| {
            parse_index(index).and_then(|index| match prefix {
                b'x' if index <= 30 => Some(64),
                b'w' if index <= 30 => Some(32),
                _ => None,
            })
        }),
    }
}

pub(crate) fn float_width_bits(name: &str) -> Option<&'static [u8]> {
    let (&prefix, index) = name.as_bytes().split_first()?;
    let index = parse_index(index)?;
    if index > 31 {
        return None;
    }

    match prefix {
        b'v' | b'q' => Some(&[32, 64]),
        b's' => Some(&[32]),
        b'd' => Some(&[64]),
        _ => None,
    }
}

fn parse_index(index: &[u8]) -> Option<u8> {
    if index.is_empty() || (index.len() > 1 && index[0] == b'0') {
        return None;
    }
    if !index.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(index).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{family, integer_width_bits, is_register, is_vector};

    #[test]
    fn malformed_and_non_ascii_names_are_not_registers() {
        for name in ["", "x", "x31", "v32", "x00", "x01", "v00", "é", "xé", "é0"] {
            assert!(!is_register(name), "{name:?}");
            assert!(!is_vector(name), "{name:?}");
        }
    }

    #[test]
    fn families_and_integer_widths_follow_aarch64_aliases() {
        assert_eq!(family("x0").as_deref(), Some("x0"));
        assert_eq!(family("w0").as_deref(), Some("x0"));
        assert_eq!(family("v8").as_deref(), Some("v8"));
        assert_eq!(family("d8").as_deref(), Some("v8"));
        assert_eq!(integer_width_bits("x0"), Some(64));
        assert_eq!(integer_width_bits("w0"), Some(32));
    }
}
