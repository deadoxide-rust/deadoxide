//! pz-dump javachars: moved out of pz-dump.rs unchanged (see `route` for the arms).


/// `pz-dump javachars <root>`: java.lang.Character.isDigit/isLowerCase/isUpperCase of every UTF-16 unit, as
/// `JavaCharsProbe` prints them.
pub fn javachars() -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::java_chars::{is_digit, is_lower_case, is_upper_case};
    let mut out = String::new();
    for c in 0..=u16::MAX {
        let f = u8::from(is_digit(c))
            | (u8::from(is_lower_case(c)) << 1)
            | (u8::from(is_upper_case(c)) << 2);
        if f != 0 {
            let _ = writeln!(out, "{c:x} {f}");
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("javachars") if a.len() == 3 => javachars(),
        _ => return None,
    })
}
