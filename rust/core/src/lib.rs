//! OmniClock core: everything that is not screen or Android plumbing.
//!
//! The Android app is a thin Java layer (alarm scheduling, sound, notifications and
//! widgets, which Android only offers to Java) around this crate and the Rust UI.

pub mod alarm;
pub mod api;
pub mod dots;
pub mod migrate;
pub mod store;
pub mod timer;
pub mod world;

pub use alarm::Alarm;
pub use store::{Event, Settings, State, Store, Theme};

/// "07:05" in 24-hour mode, "7:05" in 12-hour mode (the AM/PM is shown separately).
pub fn format_hm(hour: u32, minute: u32, is24: bool) -> String {
    if is24 {
        format!("{hour:02}:{minute:02}")
    } else {
        let h = match hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h}:{minute:02}")
    }
}

pub fn am_pm(hour: u32) -> &'static str {
    if hour < 12 {
        "AM"
    } else {
        "PM"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hm() {
        assert_eq!(super::format_hm(7, 5, true), "07:05");
        assert_eq!(super::format_hm(0, 5, false), "12:05");
        assert_eq!(super::format_hm(13, 41, false), "1:41");
        assert_eq!(super::am_pm(12), "PM");
    }
}
