//! zombie.util.PZCalendar (the global `Calendar` too), java.util.Date and java.text.SimpleDateFormat as Lua values.
//! The JVM's default time zone is taken to be UTC (zombie::java_calendar: the zone the oracle runs the original in;
//! a player's own zone is not ported) and the clock is the host's (`J2SEPlatform::current_time_millis`, what
//! `System.currentTimeMillis()` reads in the original). Same conventions as `exposed_methods`.
use std::rc::Rc;

use super::exposed_methods::{
    hash, ret, ret_str, string_arg_nn, type_error, ud, want_args, with_this,
};
use super::exposer::{Fail, Imp, JavaStatics};
use crate::java_calendar::{compute_fields, date_to_string};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{
    classes::OBJECT, JavaClass, Object, Throwable, Userdata,
};
use crate::zombie::lua::exposer::class_named;

const PZ_CALENDAR: &str = "zombie.util.PZCalendar";
const SIMPLE_DATE_FORMAT: &str = "java.text.SimpleDateFormat";

static DATE_CLASS: JavaClass = JavaClass {
    name: "java.util.Date",
    superclass: Some(&OBJECT),
    interfaces: &[],
};

/// java.util.Date as a Lua value: its time in milliseconds.
pub struct DateObject(pub i64);

impl Userdata for DateObject {
    fn class(&self) -> &'static JavaClass {
        &DATE_CLASS
    }
    /// java.util.Date.toString (the default zone: UTC)
    fn java_to_string(&self) -> String {
        date_to_string(self.0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.util.PZCalendar as a Lua value: its java.util.Calendar (a GregorianCalendar in the default zone) as the
/// calendar's time in milliseconds.
pub struct PZCalendarObject(pub std::cell::Cell<i64>);

impl Userdata for PZCalendarObject {
    fn class(&self) -> &'static JavaClass {
        class_named(PZ_CALENDAR)
    }
    fn java_to_string(&self) -> String {
        format!("{PZ_CALENDAR}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `new PZCalendar(calendar)` over a calendar at `millis` (the probe input that pins luagame's clock makes these).
pub fn pz_calendar_at(millis: i64) -> Object {
    ud(Rc::new(PZCalendarObject(std::cell::Cell::new(millis))))
}

/// One piece of a compiled SimpleDateFormat pattern.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    /// A pattern letter repeated `count` times.
    Field(char, usize),
    Literal(String),
}

/// java.text.SimpleDateFormat as a Lua value: its compiled pattern.
pub struct SimpleDateFormatObject {
    pattern: String,
    compiled: Vec<Piece>,
}

impl Userdata for SimpleDateFormatObject {
    fn class(&self) -> &'static JavaClass {
        class_named(SIMPLE_DATE_FORMAT)
    }
    fn java_to_string(&self) -> String {
        format!("{SIMPLE_DATE_FORMAT}@{:x}", java_string_hash(&self.pattern))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// String.hashCode (SimpleDateFormat.hashCode is `pattern.hashCode()`).
fn java_string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

/// java.text.DateFormatSymbols.patternChars: the pattern letters SimpleDateFormat.compile accepts.
const PATTERN_CHARS: &str = "GyMdkHmsSEDFwWahKzZYuXL";

/// An IllegalArgumentException of SimpleDateFormat.compile.
fn illegal(message: String) -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.IllegalArgumentException",
        message: Some(message),
    })
}

/// java.text.SimpleDateFormat.compile: runs of the same pattern letter, quoted text (`''` is a quote) and other
/// characters as literals; a letter outside `PATTERN_CHARS` or an unterminated quote is an IllegalArgumentException.
fn compile(pattern: &str) -> Result<Vec<Piece>, Fail> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out: Vec<Piece> = Vec::new();
    let mut literal = String::new();
    let mut in_quote = false;
    let mut i = 0;
    let flush = |literal: &mut String, out: &mut Vec<Piece>| {
        if !literal.is_empty() {
            out.push(Piece::Literal(std::mem::take(literal)));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if i + 1 < chars.len() && chars[i + 1] == '\'' {
                literal.push('\'');
                i += 2;
                continue;
            }
            in_quote = !in_quote;
            i += 1;
            continue;
        }
        if in_quote || !c.is_ascii_alphabetic() {
            literal.push(c);
            i += 1;
            continue;
        }
        if !PATTERN_CHARS.contains(c) {
            return Err(illegal(format!("Illegal pattern character '{c}'")));
        }
        let mut count = 1;
        while i + count < chars.len() && chars[i + count] == c {
            count += 1;
        }
        flush(&mut literal, &mut out);
        out.push(Piece::Field(c, count));
        i += count;
    }
    if in_quote {
        return Err(illegal("Unterminated quote".into()));
    }
    flush(&mut literal, &mut out);
    Ok(out)
}

/// SimpleDateFormat.zeroPaddingNumber with the English DecimalFormat: at least `min` digits, at most `max` (the
/// low ones), no grouping.
fn zero_padding_number(value: i32, min: usize, max: usize) -> String {
    let digits = value.unsigned_abs().to_string();
    let digits = if digits.len() > max {
        digits[digits.len() - max..].to_string()
    } else {
        digits
    };
    let mut s = String::new();
    if value < 0 {
        s.push('-');
    }
    for _ in digits.len()..min {
        s.push('0');
    }
    s.push_str(&digits);
    s
}

/// `new SimpleDateFormat(pattern).format(new Date(time))`
pub(super) fn format_date(pattern: &str, time: i64) -> Result<String, Fail> {
    format(&compile(pattern)?, time)
}

/// java.text.SimpleDateFormat.format(Date) / subFormat for the numeric fields; month and day names, the era, the
/// zone and the week fields are not ported.
fn format(compiled: &[Piece], time: i64) -> Result<String, Fail> {
    let f = compute_fields(time);
    let mut out = String::new();
    for p in compiled {
        match *p {
            Piece::Literal(ref s) => out.push_str(s),
            Piece::Field(c, count) => {
                let value = match c {
                    // `count != 2` pads to count; 2 keeps the last two digits
                    'y' => {
                        if count == 2 {
                            out.push_str(&zero_padding_number(f.year, 2, 2));
                        } else {
                            out.push_str(&zero_padding_number(f.year, count, usize::MAX));
                        }
                        continue;
                    }
                    'M' if count <= 2 => f.month + 1,
                    'd' => f.day_of_month,
                    'H' => f.hour_of_day,
                    'k' => {
                        if f.hour_of_day == 0 {
                            24
                        } else {
                            f.hour_of_day
                        }
                    }
                    'K' => f.hour(),
                    'h' => {
                        if f.hour() == 0 {
                            12
                        } else {
                            f.hour()
                        }
                    }
                    'm' => f.minute,
                    's' => f.second,
                    'S' => f.millisecond,
                    _ => {
                        return Err(Fail::Lua(Throwable::runtime(format!(
                            "not ported: SimpleDateFormat pattern letter {c} x{count}"
                        ))))
                    }
                };
                out.push_str(&zero_padding_number(value, count, usize::MAX));
            }
        }
    }
    Ok(out)
}

/// The Date argument of a method (null is a NullPointerException where the method dereferences it).
fn date_arg(cf: &FrameRef, i: i32) -> Result<i64, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<DateObject>() {
            Some(d) => Ok(d.0),
            None => Err(type_error("java.util.Date", &Object::Userdata(u))),
        },
        Object::Nil => Err(super::exposed_methods::npe()),
        o => Err(type_error("java.util.Date", &o)),
    }
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.util.PZCalendar.getInstance: `new PZCalendar(Calendar.getInstance())`, a calendar at the clock's
        // time (System.currentTimeMillis: the host's clock)
        (PZ_CALENDAR, "getInstance") => |s: &Rc<JavaStatics>, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, pz_calendar_at(s.platform.current_time_millis.get()))
        },
        // java.text.SimpleDateFormat(String, Locale): the pattern compiled; the Locale's symbols are the English
        // ones (any non-null Locale: other locales' symbols and digits are not ported)
        (SIMPLE_DATE_FORMAT, "new") => |_, _, cf, n| {
            if n != 2 {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: SimpleDateFormat.new with these arguments",
                )));
            }
            let pattern = string_arg_nn(cf, 0)?;
            match cf.get(1) {
                Object::Userdata(u) if u.class().name == "java.util.Locale" => {}
                Object::Nil => return Err(super::exposed_methods::npe()),
                o => return Err(type_error("java.util.Locale", &o)),
            }
            let compiled = compile(&pattern)?;
            ret(
                cf,
                ud(Rc::new(SimpleDateFormatObject { pattern, compiled })),
            )
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.util.PZCalendar.getTime: `calendar.getTime()`, a new Date
        (PZ_CALENDAR, "getTime") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_this!(cf, PZCalendarObject, c, c.0.get());
            ret(cf, ud(Rc::new(DateObject(t))))
        },
        // zombie.util.PZCalendar.getTimeInMillis
        (PZ_CALENDAR, "getTimeInMillis") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_this!(cf, PZCalendarObject, c, c.0.get());
            ret(cf, Object::Number(t as f64))
        },
        // zombie.util.PZCalendar.setTimeInMillis (a Lua number through Double.longValue)
        (PZ_CALENDAR, "setTimeInMillis") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let t = match cf.get(1) {
                Object::Number(d) => d as i64,
                o => return Err(type_error("long", &o)),
            };
            with_this!(cf, PZCalendarObject, c, c.0.set(t));
            Ok(0)
        },
        // java.text.DateFormat.format(Date) (the one-argument overload)
        (SIMPLE_DATE_FORMAT, "format") => |_, _, cf, n| {
            if n != 2 {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: SimpleDateFormat.format with these arguments",
                )));
            }
            let t = date_arg(cf, 1)?;
            let s = with_this!(cf, SimpleDateFormatObject, f, format(&f.compiled, t))?;
            ret_str(cf, Some(&s))
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SimpleDateFormat("yyyy-MM-dd_HH-mm-ss").format at 2025-11-26 13:32:05.123 UTC, the value the JDK gives
    /// (independent: the date from its epoch milliseconds, `date -u -d @1764163925`).
    #[test]
    fn formats_the_save_name_pattern() {
        let c = compile("yyyy-MM-dd_HH-mm-ss").unwrap_or_default();
        assert_eq!(
            format(&c, 1_764_163_925_123).ok().as_deref(),
            Some("2025-11-26_13-32-05")
        );
    }
}
