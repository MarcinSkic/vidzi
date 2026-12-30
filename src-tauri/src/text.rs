//! Lengths of text in UTF-16 code units, which is how Windows and Discord count their limits.

pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Cuts `text` to at most `max` UTF-16 code units, ending with `…`.
/// Whole `char`s only, so an emoji (two code units) is never split in half. `max` is at least 1.
pub fn cut_to_utf16(text: &str, max: usize) -> String {
    if utf16_len(text) <= max {
        return text.to_string();
    }
    let ellipsis = '…';
    let budget = max - ellipsis.len_utf16();
    let mut used = 0;
    let mut result = String::new();
    for c in text.chars() {
        used += c.len_utf16();
        if used > budget {
            break;
        }
        result.push(c);
    }
    // No dangling line break or space before the `…`.
    let mut result = result.trim_end().to_string();
    result.push(ellipsis);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_to_utf16_keeps_a_text_at_the_limit() {
        let text = cut_to_utf16(&"🎵".repeat(100), 127);
        assert_eq!(text, format!("{}…", "🎵".repeat(63)));
        assert_eq!(utf16_len(&text), 127);
        let exact = "x".repeat(127);
        assert_eq!(cut_to_utf16(&exact, 127), exact);
        assert_eq!(cut_to_utf16("abc", 1), "…");
    }
}
