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

#[derive(Clone, Copy)]
pub enum Icon {
    Folder,
    Ready,
    Pending,
    Error,
    Warning,
}

impl Icon {
    fn rows(self) -> [u8; 8] {
        match self {
            Self::Folder => [0, 0x70, 0x48, 0x7e, 0x42, 0x42, 0x7e, 0],
            Self::Ready => [0, 0x02, 0x04, 0x08, 0x90, 0x60, 0x20, 0],
            Self::Pending => [0x3c, 0x4a, 0x91, 0x81, 0x81, 0x89, 0x52, 0x3c],
            Self::Error => [0x3c, 0x42, 0x85, 0x89, 0x91, 0xa1, 0x42, 0x3c],
            Self::Warning => [0x18, 0x18, 0x18, 0x18, 0, 0x18, 0x18, 0],
        }
    }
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
        self.draw_text(x, y, text, lit, usize::from(self.geometry.width));
    }

    fn draw_text(&mut self, x: usize, y: usize, text: &str, lit: bool, right: usize) {
        let columns = right.saturating_sub(x) / 6;
        for (column, character) in text.chars().take(columns).enumerate() {
            let rows = glyph(character);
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
        self.center(title, 1);
        self.rect(0, 9, usize::from(self.geometry.width), 1, true);
    }

    pub fn center(&mut self, text: &str, y: usize) {
        let width = usize::from(self.geometry.width);
        let text_width = text.chars().count().saturating_mul(6);
        self.text(width.saturating_sub(text_width) / 2, y, text, true);
    }

    pub fn menu(
        &mut self,
        title: &str,
        rows: &[(impl AsRef<str>, Option<Icon>)],
        selected: usize,
        page_size: usize,
    ) {
        self.title(title);
        let width = usize::from(self.geometry.width);
        let content_height = usize::from(self.geometry.height).saturating_sub(11);
        let page = (content_height / 10).max(1).min(page_size);
        let height = content_height / page;
        let selected = selected.min(rows.len().saturating_sub(1));
        let first = (selected / page * page).min(rows.len().saturating_sub(page));
        let scrollbar = rows.len() > page;
        let right = if scrollbar { width - 4 } else { width };
        for (index, (label, icon)) in rows.iter().enumerate().skip(first).take(page) {
            let y = 11 + (index - first) * height;
            let highlight = index == selected;
            if highlight {
                self.rect(0, y, right, height, true);
            }
            let text_x = if let Some(icon) = icon {
                for (dy, bits) in icon.rows().into_iter().enumerate() {
                    for dx in 0..8 {
                        if bits & (128 >> dx) != 0 {
                            self.geometry.pixel(
                                self.pixels,
                                1 + dx,
                                y + (height - 8) / 2 + dy,
                                !highlight,
                            );
                        }
                    }
                }
                11
            } else {
                2
            };
            self.draw_text(
                text_x,
                y + (height - 7) / 2,
                label.as_ref(),
                !highlight,
                right,
            );
        }
        if scrollbar {
            let thumb = (content_height * page / rows.len()).max(3);
            let offset = first * (content_height - thumb) / (rows.len() - page);
            self.rect(width - 2, 11, 1, content_height, true);
            self.rect(width - 3, 11 + offset, 3, thumb, true);
        }
    }

    pub fn overlay(&mut self, text: &str) {
        let width = usize::from(self.geometry.width);
        let height = usize::from(self.geometry.height);
        let label_width = (6 * text.chars().count() + 12).min(width);
        let x = (width - label_width) / 2;
        let y = (height - 13) / 2;
        self.rect(x, y, label_width, 13, true);
        self.rect(x + 1, y + 1, label_width - 2, 11, false);
        self.center(text, y + 3);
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
        'a' | 'а' => [0, 0, 14, 1, 15, 17, 15],
        'b' => [16, 16, 30, 17, 17, 17, 30],
        'c' | 'с' => [0, 0, 14, 17, 16, 17, 14],
        'd' => [1, 1, 15, 17, 17, 17, 15],
        'e' | 'е' => [0, 0, 14, 17, 31, 16, 14],
        'f' => [6, 9, 8, 28, 8, 8, 8],
        'g' => [0, 0, 15, 17, 15, 1, 14],
        'h' => [16, 16, 30, 17, 17, 17, 17],
        'i' => [4, 0, 12, 4, 4, 4, 14],
        'j' => [2, 0, 6, 2, 2, 18, 12],
        'k' => [16, 16, 18, 20, 24, 20, 18],
        'l' => [12, 4, 4, 4, 4, 4, 14],
        'm' => [0, 0, 26, 21, 21, 21, 21],
        'n' => [0, 0, 30, 17, 17, 17, 17],
        'o' | 'о' => [0, 0, 14, 17, 17, 17, 14],
        'p' | 'р' => [0, 0, 30, 17, 30, 16, 16],
        'q' => [0, 0, 15, 17, 15, 1, 1],
        'r' => [0, 0, 22, 25, 16, 16, 16],
        's' => [0, 0, 15, 16, 14, 1, 30],
        't' => [8, 8, 28, 8, 8, 9, 6],
        'u' => [0, 0, 17, 17, 17, 19, 13],
        'v' => [0, 0, 17, 17, 17, 10, 4],
        'w' => [0, 0, 17, 17, 21, 21, 10],
        'x' | 'х' => [0, 0, 17, 10, 4, 10, 17],
        'y' | 'у' => [0, 0, 17, 17, 15, 1, 14],
        'z' => [0, 0, 31, 2, 4, 8, 31],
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
        'б' => [3, 12, 16, 30, 17, 17, 14],
        'в' => [0, 0, 30, 17, 30, 17, 30],
        'г' => [0, 0, 31, 16, 16, 16, 16],
        'д' => [0, 0, 14, 10, 10, 31, 17],
        'ё' => [10, 0, 14, 17, 31, 16, 14],
        'ж' => [0, 0, 21, 14, 4, 14, 21],
        'з' => [0, 0, 30, 1, 6, 1, 30],
        'и' => [0, 0, 17, 19, 21, 25, 17],
        'й' => [10, 4, 17, 19, 21, 25, 17],
        'к' => [0, 0, 17, 18, 28, 18, 17],
        'л' => [0, 0, 7, 9, 9, 9, 17],
        'м' => [0, 0, 17, 27, 21, 17, 17],
        'н' => [0, 0, 17, 17, 31, 17, 17],
        'п' => [0, 0, 31, 17, 17, 17, 17],
        'т' => [0, 0, 31, 4, 4, 4, 4],
        'ф' => [4, 4, 14, 21, 21, 14, 4],
        'ц' => [0, 0, 18, 18, 18, 31, 1],
        'ч' => [0, 0, 17, 17, 15, 1, 1],
        'ш' => [0, 0, 21, 21, 21, 21, 31],
        'щ' => [0, 0, 21, 21, 21, 31, 1],
        'ъ' => [0, 0, 24, 8, 14, 9, 14],
        'ы' => [0, 0, 17, 17, 29, 21, 29],
        'ь' => [0, 0, 16, 16, 30, 17, 30],
        'э' => [0, 0, 14, 1, 7, 1, 14],
        'ю' => [0, 0, 18, 21, 29, 21, 18],
        'я' => [0, 0, 15, 17, 15, 9, 17],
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
