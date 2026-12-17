//! Keep WebKitGTK's garbage collector off the signals Dictus listens to (Linux, #132).
//!
//! JavaScriptCore suspends and resumes threads with a signal to scan their stacks for
//! the garbage collector. On Linux that signal is `SIGUSR1` unless `JSC_SIGNAL_FOR_GC`
//! names another one: WebKit reads it once, with `sscanf("%d")`, when it initialises its
//! threading (`Source/WTF/wtf/posix/ThreadingPOSIX.cpp`). Dictus reads `SIGUSR1` and
//! `SIGUSR2` as remote controls, so each garbage collection started a Smart Mode
//! recording, and an external `kill -USR1` ran into JavaScriptCore's handler and crashed.
//!
//! JavaScriptCore also parses every `JSC_*` variable as one of its options, so it prints
//! "invalid option" for this one; under `JSC_validateOptions=true`, a WebKit debugging
//! option that rejects any unknown `JSC_*` variable, it aborts at startup instead.

use log::{info, warn};
use std::ffi::OsStr;

/// The variable JavaScriptCore reads to pick its thread suspend/resume signal.
pub const JSC_SIGNAL_FOR_GC: &str = "JSC_SIGNAL_FOR_GC";

/// The GC signal is `SIGRTMIN + 4`: a real-time signal, so never `SIGUSR1`/`SIGUSR2`,
/// clear of the lowest real-time numbers that other libraries reach for first.
const OFFSET_FROM_SIGRTMIN: i32 = 4;

/// The value to give `JSC_SIGNAL_FOR_GC`, or `None` to leave the environment alone.
///
/// `current` is the variable's value at startup. Any value, even empty or invalid, is the
/// user's choice and is kept. `sigrtmin` and `sigrtmax` are the process's real-time range
/// (`libc::SIGRTMIN()`, `libc::SIGRTMAX()`), passed in so this stays pure.
pub fn gc_signal_to_set(current: Option<&OsStr>, sigrtmin: i32, sigrtmax: i32) -> Option<String> {
    if current.is_some() {
        return None;
    }
    let signal = sigrtmin.checked_add(OFFSET_FROM_SIGRTMIN)?;
    (signal <= sigrtmax).then(|| signal.to_string())
}

/// The signal JavaScriptCore will use for the value `value`, when it is one Dictus reads
/// as a remote control (`SIGUSR1`, `SIGUSR2`). Follows WebKit's `sscanf("%d")`: leading
/// whitespace, an optional sign, digits; no number at all leaves WebKit on `SIGUSR1`.
pub fn conflicting_gc_signal(value: &str) -> Option<i32> {
    let s = value.trim_start();
    let end = s
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '+' || c == '-'))))
        .map_or(s.len(), |(i, _)| i);
    let signal = s[..end].parse::<i32>().unwrap_or(libc::SIGUSR1);
    [libc::SIGUSR1, libc::SIGUSR2]
        .contains(&signal)
        .then_some(signal)
}

/// Set `JSC_SIGNAL_FOR_GC` unless the user already did.
///
/// Call first thing in `main()`, before any thread exists (`set_var` is not thread-safe)
/// and before WebKit starts. Child processes inherit the variable: WebKit's web and
/// network processes then use the same signal, and any other program only reads it if it
/// embeds JavaScriptCore, where it changes that program's own GC signal and nothing else.
pub fn set_default_gc_signal() {
    if let Some(value) = gc_signal_to_set(
        std::env::var_os(JSC_SIGNAL_FOR_GC).as_deref(),
        libc::SIGRTMIN(),
        libc::SIGRTMAX(),
    ) {
        std::env::set_var(JSC_SIGNAL_FOR_GC, value);
    }
}

/// Log the GC signal in use, and warn when it is one Dictus reads as a remote control.
/// Call once logging is up.
pub fn log_gc_signal() {
    let Some(value) = std::env::var_os(JSC_SIGNAL_FOR_GC) else {
        return;
    };
    let value = value.to_string_lossy();
    info!("{JSC_SIGNAL_FOR_GC}={value}");
    if let Some(signal) = conflicting_gc_signal(&value) {
        warn!(
            "{JSC_SIGNAL_FOR_GC}={value} makes WebKit's garbage collector send signal {signal}, \
             which Dictus reads as a remote control: recordings may start on their own. \
             Unset it, or choose a signal other than SIGUSR1 and SIGUSR2."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt_range() -> (i32, i32) {
        (libc::SIGRTMIN(), libc::SIGRTMAX())
    }

    #[test]
    fn unset_variable_gets_a_real_time_signal_other_than_sigusr() {
        let (min, max) = rt_range();
        let value = gc_signal_to_set(None, min, max).expect("a signal is set");
        let signal: i32 = value.parse().expect("a decimal number, as WebKit reads it");
        assert_ne!(signal, libc::SIGUSR1);
        assert_ne!(signal, libc::SIGUSR2);
        assert!(
            (min..=max).contains(&signal),
            "{signal} not in {min}..={max}"
        );
        assert_eq!(conflicting_gc_signal(&value), None);
    }

    #[test]
    fn user_value_is_kept_as_is() {
        let (min, max) = rt_range();
        for user in ["10", "12", "40", "", "not-a-number"] {
            assert_eq!(gc_signal_to_set(Some(OsStr::new(user)), min, max), None);
        }
    }

    #[test]
    fn no_signal_when_the_real_time_range_is_too_small() {
        assert_eq!(gc_signal_to_set(None, 34, 36), None);
    }

    #[test]
    fn user_sigusr_values_are_flagged() {
        let usr1 = libc::SIGUSR1.to_string();
        let usr2 = libc::SIGUSR2.to_string();
        assert_eq!(conflicting_gc_signal(&usr1), Some(libc::SIGUSR1));
        assert_eq!(conflicting_gc_signal(&usr2), Some(libc::SIGUSR2));
        assert_eq!(
            conflicting_gc_signal(&format!(" {usr2}x")),
            Some(libc::SIGUSR2)
        );
        // WebKit falls back to SIGUSR1 when it finds no number.
        assert_eq!(conflicting_gc_signal(""), Some(libc::SIGUSR1));
        assert_eq!(conflicting_gc_signal("abc"), Some(libc::SIGUSR1));
        assert_eq!(conflicting_gc_signal("40"), None);
    }
}
