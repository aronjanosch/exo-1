//! A small canvas, a 5x7 font and a PNG writer (stored deflate blocks).
use std::path::Path;

pub type Rgb = [u8; 3];

pub struct Image {
    pub w: usize,
    pub h: usize,
    px: Vec<u8>,
}

/// Five columns per glyph, bit 0 at the top.
const FONT: &[(char, [u8; 5])] = &[
    ('0', [0x3E, 0x51, 0x49, 0x45, 0x3E]), ('1', [0x00, 0x42, 0x7F, 0x40, 0x00]), ('2', [0x42, 0x61, 0x51, 0x49, 0x46]),
    ('3', [0x21, 0x41, 0x45, 0x4B, 0x31]), ('4', [0x18, 0x14, 0x12, 0x7F, 0x10]), ('5', [0x27, 0x45, 0x45, 0x45, 0x39]),
    ('6', [0x3C, 0x4A, 0x49, 0x49, 0x30]), ('7', [0x01, 0x71, 0x09, 0x05, 0x03]), ('8', [0x36, 0x49, 0x49, 0x49, 0x36]),
    ('9', [0x06, 0x49, 0x49, 0x29, 0x1E]), ('A', [0x7E, 0x11, 0x11, 0x11, 0x7E]), ('B', [0x7F, 0x49, 0x49, 0x49, 0x36]),
    ('C', [0x3E, 0x41, 0x41, 0x41, 0x22]), ('D', [0x7F, 0x41, 0x41, 0x22, 0x1C]), ('E', [0x7F, 0x49, 0x49, 0x49, 0x41]),
    ('F', [0x7F, 0x09, 0x09, 0x09, 0x01]), ('G', [0x3E, 0x41, 0x49, 0x49, 0x7A]), ('H', [0x7F, 0x08, 0x08, 0x08, 0x7F]),
    ('I', [0x00, 0x41, 0x7F, 0x41, 0x00]), ('J', [0x20, 0x40, 0x41, 0x3F, 0x01]), ('K', [0x7F, 0x08, 0x14, 0x22, 0x41]),
    ('L', [0x7F, 0x40, 0x40, 0x40, 0x40]), ('M', [0x7F, 0x02, 0x0C, 0x02, 0x7F]), ('N', [0x7F, 0x04, 0x08, 0x10, 0x7F]),
    ('O', [0x3E, 0x41, 0x41, 0x41, 0x3E]), ('P', [0x7F, 0x09, 0x09, 0x09, 0x06]), ('Q', [0x3E, 0x41, 0x51, 0x21, 0x5E]),
    ('R', [0x7F, 0x09, 0x19, 0x29, 0x46]), ('S', [0x46, 0x49, 0x49, 0x49, 0x31]), ('T', [0x01, 0x01, 0x7F, 0x01, 0x01]),
    ('U', [0x3F, 0x40, 0x40, 0x40, 0x3F]), ('V', [0x1F, 0x20, 0x40, 0x20, 0x1F]), ('W', [0x3F, 0x40, 0x38, 0x40, 0x3F]),
    ('X', [0x63, 0x14, 0x08, 0x14, 0x63]), ('Y', [0x07, 0x08, 0x70, 0x08, 0x07]), ('Z', [0x61, 0x51, 0x49, 0x45, 0x43]),
    ('.', [0x00, 0x60, 0x60, 0x00, 0x00]), ('-', [0x08, 0x08, 0x08, 0x08, 0x08]), ('_', [0x40, 0x40, 0x40, 0x40, 0x40]),
];

impl Image {
    pub fn new(w: usize, h: usize) -> Image {
        Image { w, h, px: vec![0; w * h * 3] }
    }

    pub fn set(&mut self, x: usize, y: usize, c: Rgb) {
        if x < self.w && y < self.h {
            let i = (y * self.w + x) * 3;
            self.px[i..i + 3].copy_from_slice(&c);
        }
    }

    pub fn text(&mut self, x: usize, y: usize, scale: usize, s: &str) {
        for (i, c) in s.chars().enumerate() {
            let Some((_, cols)) = FONT.iter().find(|g| g.0 == c.to_ascii_uppercase()) else { continue };
            for (col, bits) in cols.iter().enumerate() {
                for row in (0..7).filter(|r| bits >> r & 1 == 1) {
                    for d in 0..scale * scale {
                        self.set(x + (i * 6 + col) * scale + d % scale, y + row * scale + d / scale, [230, 230, 230]);
                    }
                }
            }
        }
    }

    pub fn paste(&mut self, other: &Image, x: usize, y: usize) {
        for row in 0..other.h {
            for col in 0..other.w {
                let i = (row * other.w + col) * 3;
                self.set(x + col, y + row, [other.px[i], other.px[i + 1], other.px[i + 2]]);
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut raw = Vec::with_capacity((self.w * 3 + 1) * self.h);
        for row in self.px.chunks(self.w * 3) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        let mut z = vec![0x78, 0x01];
        let blocks = raw.chunks(0xFFFF).count();
        for (i, b) in raw.chunks(0xFFFF).enumerate() {
            z.push((i + 1 == blocks) as u8);
            let len = b.len() as u16;
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&(!len).to_le_bytes());
            z.extend_from_slice(b);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &v in &raw {
            a = (a + v as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&(b << 16 | a).to_be_bytes());

        let mut head = Vec::new();
        head.extend_from_slice(&(self.w as u32).to_be_bytes());
        head.extend_from_slice(&(self.h as u32).to_be_bytes());
        head.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
        for (kind, data) in [(b"IHDR", &head[..]), (b"IDAT", &z), (b"IEND", &[])] {
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let from = png.len();
            png.extend_from_slice(kind);
            png.extend_from_slice(data);
            let crc = !png[from..].iter().fold(!0u32, |c, &v| (0..8).fold(c ^ v as u32, |c, _| c >> 1 ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1))));
            png.extend_from_slice(&crc.to_be_bytes());
        }
        std::fs::write(path, png)
    }
}
