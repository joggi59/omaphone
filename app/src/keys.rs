//! From Linux's numbers for the keys to those a keyboard sends, which the
//! iPhone expects. Letters go by their place, so the iPhone's own keyboard
//! setting decides what they write.

use crate::typist::{COMMAND, OPTION};

/// 0 for a key the iPhone has no use for.
pub fn usage(code: u32) -> u16 {
    const ROW1: [u16; 10] = [0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13]; // q to p
    const ROW2: [u16; 9] = [0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F]; // a to l
    const ROW3: [u16; 7] = [0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10]; // z to m
    let c = code as usize;
    match code {
        1 => 0x29,                               // escape
        2..=11 => 0x1E + (code - 2) as u16,      // 1 to 0
        12 => 0x2D, 13 => 0x2E,                  // - =
        14 => 0x2A, 15 => 0x2B,                  // backspace, tab
        16..=25 => ROW1[c - 16],
        26 => 0x2F, 27 => 0x30, 28 => 0x28,      // [ ] enter
        30..=38 => ROW2[c - 30],
        39 => 0x33, 40 => 0x34, 41 => 0x35,      // ; ' `
        42 => 0xE1, 54 => 0xE5, 43 => 0x31,      // shifts, backslash
        44..=50 => ROW3[c - 44],
        51 => 0x36, 52 => 0x37, 53 => 0x38,      // , . /
        56 => 0xE2, 100 => 0xE6,                 // alts
        57 => 0x2C, 58 => 0x39, 86 => 0x64,      // space, caps lock, the 102nd
        71..=73 => 0x5F + (code - 71) as u16,    // the keypad
        75..=77 => 0x5C + (code - 75) as u16,
        79..=81 => 0x59 + (code - 79) as u16,
        82 => 0x62, 96 => 0x58,
        102 => 0x4A, 103 => 0x52, 104 => 0x4B, 105 => 0x50, 106 => 0x4F, 107 => 0x4D, 108 => 0x51, 109 => 0x4E, 111 => 0x4C,
        _ => 0,
    }
}
/// With Ctrl, or with the key that a Mac has for it: what is held on the iPhone, and what
/// is pressed. It does what Command does there, so Ctrl+C copies on both. But what goes by
/// whole words here would go by whole lines: that is Option there.
pub fn chord(code: u32, ctrl: bool) -> Option<(u16, u16)> {
    let words = matches!(code, 14 | 105 | 106 | 111); // backspace, left, right, delete
    match usage(code) { 0 => None, u => Some((if ctrl && words { OPTION } else { COMMAND }, u)) }
}
/// On the lock screen the row of digits writes digits, with or without Shift.
pub fn digit(code: u32) -> u16 { match code { 2..=10 => 0x59 + (code - 2) as u16, 11 => 0x62, _ => 0 } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letters_and_digits() {
        // a, z, q, m, p, l
        assert_eq!([30, 44, 16, 50, 25, 38].map(usage), [0x04, 0x1D, 0x14, 0x10, 0x13, 0x0F]);
        assert_eq!([2, 10, 11].map(usage), [0x1E, 0x26, 0x27]);
        assert_eq!([2, 10, 11, 30].map(digit), [0x59, 0x61, 0x62, 0]);
        assert_eq!([71, 77, 79, 82].map(usage), [0x5F, 0x5E, 0x59, 0x62]);
        assert_eq!([29, 125, 59].map(usage), [0, 0, 0]);
        // Ctrl+C, Ctrl+Backspace, Super+Backspace, Ctrl+Right, Ctrl+Up.
        assert_eq!([(46, true), (14, true), (14, false), (106, true), (103, true)].map(|(c, ctrl)| chord(c, ctrl).unwrap()), [(0xE3, 0x06), (0xE2, 0x2A), (0xE3, 0x2A), (0xE2, 0x4F), (0xE3, 0x52)]);
        assert_eq!(chord(59, true), None);
        // No two keys are the same one.
        let all: Vec<_> = (0..256).map(usage).filter(|u| *u != 0).collect();
        assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len());
    }
}
