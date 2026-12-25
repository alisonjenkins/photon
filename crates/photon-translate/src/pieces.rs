//! What a model has no piece for, such as an emoji, it writes byte by byte: `<0xF0><0x9F>…`.

/// `text` with those bytes put together again.
pub fn whole(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut bytes = Vec::new();
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if let Some((byte, after)) = byte(rest) {
            bytes.push(byte);
            rest = after;
            continue;
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        bytes.clear();
        out.push(next);
        rest = rest.strip_prefix(next).unwrap_or_default();
    }
    out.push_str(&String::from_utf8_lossy(&bytes));
    out
}

/// The byte that `text` starts with, and what follows it.
fn byte(text: &str) -> Option<(u8, &str)> {
    let (digits, after) = text.strip_prefix("<0x")?.split_at_checked(2)?;
    let after = after.strip_prefix('>')?;
    Some((u8::from_str_radix(digits, 16).ok()?, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_the_letters_they_are() {
        assert_eq!(whole("Hallo <0xF0><0x9F><0x8E><0x89>!"), "Hallo 🎉!");
        assert_eq!(whole("x?y<0x3D>1"), "x?y=1");
        assert_eq!(whole("<0x"), "<0x");
        assert_eq!(whole("<0xZZ> <b> ü"), "<0xZZ> <b> ü");
        assert_eq!(whole("<0xF0>a"), "\u{fffd}a");
    }
}
