//! Draws the calendar's icon for the notification area.

pub const SIZE: usize = 32;

/// 3 x 5 digits, one row per entry, highest bit on the left.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 3, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

/// BGRA, top row first. With `minutes` the page shows that number, otherwise a grid of days.
pub fn draw(minutes: Option<u32>) -> Vec<u8> {
    const PAGE: [u8; 4] = [0xf5, 0xf5, 0xf5, 0xff];
    const HEAD: [u8; 4] = [0x6e, 0x76, 0x0f, 0xff];
    const INK: [u8; 4] = [0x24, 0x1f, 0x1f, 0xff];
    let mut out = vec![0; SIZE * SIZE * 4];
    let mut fill = |x: usize, y: usize, w: usize, h: usize, color: [u8; 4]| {
        for row in y..(y + h).min(SIZE) {
            for col in x..(x + w).min(SIZE) {
                out[(row * SIZE + col) * 4..][..4].copy_from_slice(&color);
            }
        }
    };
    fill(2, 5, 28, 25, PAGE);
    fill(2, 3, 28, 6, HEAD);
    fill(8, 0, 3, 5, HEAD);
    fill(21, 0, 3, 5, HEAD);
    match minutes.filter(|m| *m < 100) {
        Some(m) => {
            let digits: Vec<usize> = m.to_string().bytes().map(|b| usize::from(b - b'0')).collect();
            let mut x = 16 - (digits.len() * 12 + (digits.len() - 1) * 2) / 2 + 1;
            for d in digits {
                for (row, bits) in DIGITS[d].iter().enumerate() {
                    for col in (0..3).filter(|c| bits >> (2 - c) & 1 == 1) {
                        fill(x + col * 4 - col.min(1) - col / 2, 11 + row * 3 + row / 3, 4, 4, INK);
                    }
                }
                x += 13;
            }
        }
        None => {
            for i in 0..9 {
                fill(6 + i % 3 * 8, 13 + i / 3 * 6, 4, 3, INK);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_draws() {
        for m in [None, Some(0), Some(7), Some(59), Some(99), Some(4000)] {
            assert_eq!(draw(m).len(), SIZE * SIZE * 4);
        }
        assert_ne!(draw(Some(4)), draw(Some(5)));
        if let Ok(dir) = std::env::var("ICON_DUMP") {
            for m in [None, Some(4), Some(12), Some(38), Some(59)] {
                let rgb: Vec<u8> = draw(m).chunks(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                let head = format!("P6 {SIZE} {SIZE} 255\n");
                std::fs::write(format!("{dir}/{}.ppm", m.unwrap_or(0)), [head.as_bytes(), &rgb].concat()).unwrap();
            }
        }
    }
}
