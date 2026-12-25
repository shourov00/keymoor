/// Answers a terminal gives by itself, such as its cursor position. Guests must not send them: the
/// host's terminal already answered. And they do not count as somebody typing.
pub fn is_terminal_answer(data: &[u8]) -> bool {
    let Some(rest) = data.strip_prefix(b"\x1b") else { return false };
    match rest {
        [b'P' | b']', _, ..] => true,
        [b'[', b'I' | b'O'] => true,
        [b'[', b'?' | b'>', ..] => true,
        // A cursor position. `1;2R` to `1;8R` are F3 with modifier keys.
        [b'[', middle @ .., b'R'] => {
            let mut parts = std::str::from_utf8(middle).unwrap_or("").split(';').map(|p| p.parse::<u32>().ok());
            matches!((parts.next(), parts.next(), parts.next()), (Some(Some(a)), Some(Some(b)), None) if a != 1 || !(2..=8).contains(&b))
        }
        [b'[', b'0', b'n'] => true,
        _ => false,
    }
}
