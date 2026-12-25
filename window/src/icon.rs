//! The program's pictures, as four bytes for each point: red, green, blue and how
//! solid it is. The files in `icons/` are made from the PNGs in `tokhog-art`.
#![cfg_attr(not(windows), allow(dead_code))]

/// Points along each side of the pictures for the tray.
pub const SIZE: u32 = 32;
pub const LOGO_SIZE: u32 = 64;
pub const LOGO: &[u8] = include_bytes!("../icons/logo-64.rgba");
pub const NO_NUMBER: &[u8] = include_bytes!("../icons/no-number.rgba");
const LIGHT: &[u8] = include_bytes!("../icons/light.rgba");
const DARK: &[u8] = include_bytes!("../icons/dark.rgba");
const LOW_LIMIT: &[u8] = include_bytes!("../icons/low-limit.rgba");

const WHITE: [u8; 3] = [255; 3];
const PLUM: [u8; 3] = [0x4A, 0x0A, 0x33];

/// Three points wide and five high, from the top left.
const DIGITS: [u16; 10] = [
    0b111_101_101_101_111,
    0b010_110_010_010_111,
    0b111_001_111_100_111,
    0b111_001_111_001_111,
    0b101_101_111_001_001,
    0b111_100_111_001_111,
    0b111_100_111_101_111,
    0b111_001_010_010_010,
    0b111_101_111_101_111,
    0b111_101_111_001_111,
];

/// `percent` on a small hog, a yellow one if the limit is running out.
pub fn number(percent: u32, hot: bool, dark_taskbar: bool) -> Vec<u8> {
    const SCALE: u32 = 4;
    /// Clear of the ears.
    const TOP: u32 = 10;
    // There is room for two digits.
    let n = percent.min(99);
    let digits = if n < 10 {
        vec![n]
    } else {
        vec![n / 10, n % 10]
    };
    let (hog, ink) = match (hot, dark_taskbar) {
        (true, _) => (LOW_LIMIT, PLUM),
        (false, true) => (DARK, PLUM),
        (false, false) => (LIGHT, WHITE),
    };
    let mut pixels = hog.to_vec();
    let wide = digits.len() as u32 * 4 * SCALE - SCALE;
    let left = (SIZE - wide) / 2;
    for y in 0..5 * SCALE {
        for x in 0..wide {
            let (digit, column) = (x / SCALE / 4, x / SCALE % 4);
            let shape = DIGITS[digits[digit as usize] as usize];
            if column < 3 && shape >> (14 - (y / SCALE * 3 + column)) & 1 == 1 {
                let at = (((TOP + y) * SIZE + left + x) * 4) as usize;
                pixels[at..at + 3].copy_from_slice(&ink);
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_fit_the_icon() {
        for n in [0, 7, 42, 100, 900] {
            let pixels = number(n, false, false);
            assert_eq!(pixels.len(), (SIZE * SIZE * 4) as usize);
            assert_ne!(pixels, LIGHT);
        }
        assert_eq!(number(100, false, true), number(99, false, true));
        assert_eq!(NO_NUMBER.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(LOGO.len(), (LOGO_SIZE * LOGO_SIZE * 4) as usize);
    }
}
