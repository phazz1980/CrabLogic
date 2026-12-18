//! Optional String metric transport over the existing net import.

pub const STRING_KIND: i32 = 3;
pub const WRITE_STRING: i32 = 35;
pub const TEXT_CAP: usize = 128;

/// Accept the valid prefix up to the String signal limit, possibly dropping one
/// incomplete character at the limit. Never replace invalid bytes with characters.
pub fn bounded_text(bytes: &[u8]) -> Option<&str> {
    let prefix = &bytes[..bytes.len().min(TEXT_CAP)];
    match core::str::from_utf8(prefix) {
        Ok(text) => Some(text),
        Err(e) if prefix.len() == TEXT_CAP && e.error_len().is_none() => {
            core::str::from_utf8(&prefix[..e.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_utf8_and_drops_only_the_partial_character_at_the_limit() {
        assert_eq!(bounded_text("Авто".as_bytes()), Some("Авто"));
        assert_eq!(bounded_text(b""), Some(""));
        assert_eq!(bounded_text(&[0xd0]), None);
        assert_eq!(bounded_text(&[0xff]), None);
        let mut text = [b'a'; TEXT_CAP + 4];
        text[TEXT_CAP - 1..TEXT_CAP + 1].copy_from_slice("Я".as_bytes());
        assert_eq!(bounded_text(&text).unwrap().len(), TEXT_CAP - 1);
        text[TEXT_CAP - 2..TEXT_CAP].copy_from_slice("Я".as_bytes());
        let actual = bounded_text(&text).unwrap();
        assert_eq!(actual.len(), TEXT_CAP);
        assert!(actual.ends_with('Я'));
        text[0] = 0xff;
        assert_eq!(bounded_text(&text), None);
    }
}
