use crate::frame::Geometry;

const SPLASH_SIDE: usize = 64;
const SPLASH_BYTES: usize = SPLASH_SIDE * SPLASH_SIDE / 8;
const SPLASH_LOGO: [u8; SPLASH_BYTES] = pack_splash(include!("../assets/splash-sh1106.rs"));

const fn pack_splash(rows: [&[u8; SPLASH_SIDE]; SPLASH_SIDE]) -> [u8; SPLASH_BYTES] {
    let mut pages = [0; SPLASH_BYTES];
    let mut y = 0;
    while y < SPLASH_SIDE {
        let page_start = (y / 8) * SPLASH_SIDE;
        let bit = 1 << (y % 8);
        let mut x = 0;
        while x < SPLASH_SIDE {
            match rows[y][x] {
                b'#' => pages[page_start + x] |= bit,
                b'.' => {}
                _ => panic!("Splash pixels must be '.' or '#'"),
            }
            x += 1;
        }
        y += 1;
    }
    pages
}

pub struct Canvas<'a> {
    pub geometry: Geometry,
    pub pixels: &'a mut [u8],
}

impl Canvas<'_> {
    pub fn splash_logo(&mut self) -> bool {
        let width = usize::from(self.geometry.width);
        if width < 120 || usize::from(self.geometry.height) < SPLASH_SIDE {
            return false;
        }
        for (page, bytes) in SPLASH_LOGO.as_chunks::<SPLASH_SIDE>().0.iter().enumerate() {
            let start = page * width;
            self.pixels[start..start + SPLASH_SIDE].copy_from_slice(bytes);
        }
        true
    }

    pub fn text(&mut self, x: usize, y: usize, text: &str, lit: bool) {
        let columns = usize::from(self.geometry.width).saturating_sub(x) / 6;
        for (column, character) in text.chars().take(columns).enumerate() {
            let rows = glyph(character.to_uppercase().next().unwrap_or(' '));
            for (dy, bits) in rows.iter().enumerate() {
                for dx in 0..5 {
                    if bits & (16 >> dx) != 0 {
                        self.geometry
                            .pixel(self.pixels, x + column * 6 + dx, y + dy, lit);
                    }
                }
            }
        }
    }

    pub fn rect(&mut self, x: usize, y: usize, width: usize, height: usize, lit: bool) {
        for py in y..(y + height).min(usize::from(self.geometry.height)) {
            for px in x..(x + width).min(usize::from(self.geometry.width)) {
                self.geometry.pixel(self.pixels, px, py, lit);
            }
        }
    }

    pub fn title(&mut self, title: &str) {
        self.text(2, 1, title, true);
        self.rect(0, 9, usize::from(self.geometry.width), 1, true);
    }

    pub fn center(&mut self, text: &str, y: usize) {
        let width = usize::from(self.geometry.width);
        let text_width = text.chars().count().saturating_mul(6);
        self.text(width.saturating_sub(text_width) / 2, y, text, true);
    }

    pub fn menu(&mut self, title: &str, rows: &[String], selected: usize, page_size: usize) {
        self.title(title);
        let page = (usize::from(self.geometry.height).saturating_sub(11) / 11)
            .max(1)
            .min(page_size);
        let selected = selected.min(rows.len().saturating_sub(1));
        let first = selected / page * page;
        for (index, row) in rows.iter().enumerate().skip(first).take(page) {
            let y = 11 + (index - first) * 11;
            let highlight = index == selected;
            if highlight {
                self.rect(0, y, usize::from(self.geometry.width), 10, true);
            }
            self.text(2, y + 1, row, !highlight);
        }
    }

    pub fn overlay(&mut self, text: &str) {
        let width = 6 * text.chars().count() + 4;
        self.rect(1, 1, width, 11, false);
        self.text(3, 3, text, true);
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch {
        'A' | 'А' => [14, 17, 17, 31, 17, 17, 17],
        'B' | 'В' => [30, 17, 17, 30, 17, 17, 30],
        'C' | 'С' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' | 'Е' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' | 'Н' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' | 'К' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' | 'М' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' | 'О' => [14, 17, 17, 17, 17, 17, 14],
        'P' | 'Р' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' | 'Т' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' | 'Х' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        'Б' => [31, 16, 16, 30, 17, 17, 30],
        'Г' => [31, 16, 16, 16, 16, 16, 16],
        'Д' => [6, 10, 10, 10, 10, 31, 17],
        'Ё' => [10, 0, 31, 16, 30, 16, 31],
        'Ж' => [21, 21, 14, 4, 14, 21, 21],
        'З' => [30, 1, 1, 14, 1, 1, 30],
        'И' => [17, 17, 19, 21, 25, 17, 17],
        'Й' => [10, 4, 17, 19, 21, 25, 17],
        'Л' => [7, 9, 9, 9, 9, 9, 17],
        'П' => [31, 17, 17, 17, 17, 17, 17],
        'У' => [17, 17, 17, 15, 1, 1, 14],
        'Ф' => [4, 14, 21, 21, 21, 14, 4],
        'Ц' => [18, 18, 18, 18, 18, 31, 1],
        'Ч' => [17, 17, 17, 15, 1, 1, 1],
        'Ш' => [21, 21, 21, 21, 21, 21, 31],
        'Щ' => [21, 21, 21, 21, 21, 31, 1],
        'Ъ' => [24, 8, 8, 14, 9, 9, 14],
        'Ы' => [17, 17, 17, 29, 21, 21, 29],
        'Ь' => [16, 16, 16, 30, 17, 17, 30],
        'Э' => [14, 17, 1, 7, 1, 17, 14],
        'Ю' => [18, 21, 21, 29, 21, 21, 18],
        'Я' => [15, 17, 17, 15, 5, 9, 17],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        ' ' => [0; 7],
        '.' => [0, 0, 0, 0, 0, 0, 4],
        ':' => [0, 4, 4, 0, 4, 4, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '!' => [4, 4, 4, 4, 4, 0, 4],
        '|' => [4; 7],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        '[' => [14, 8, 8, 8, 8, 8, 14],
        ']' => [14, 2, 2, 2, 2, 2, 14],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}
