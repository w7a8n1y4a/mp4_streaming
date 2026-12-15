use rand::random;
use std::time::{Duration, Instant};

const MAGIC: &[u8; 4] = b"PUF1";
const KEY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub width: u16,
    pub height: u16,
}

impl Geometry {
    pub fn packed_len(self) -> usize {
        usize::from(self.width) * usize::from(self.height).div_ceil(8)
    }

    pub fn pixel_len(self) -> usize {
        usize::from(self.width) * usize::from(self.height)
    }

    pub fn pixel(self, frame: &mut [u8], x: usize, y: usize, value: bool) {
        if x < usize::from(self.width) && y < usize::from(self.height) {
            let column = &mut frame[y / 8 * usize::from(self.width) + x];
            let bit = 1 << (y % 8);
            if value {
                *column |= bit;
            } else {
                *column &= !bit;
            }
        }
    }
}

pub struct Frame {
    pub geometry: Geometry,
    pub source: u64,
    pub pixels: Vec<u8>,
}

pub struct FrameEncoder {
    stream: u32,
    next: u32,
    source: Option<(Geometry, u64)>,
    previous: Vec<u8>,
    last_key: Option<Instant>,
}

pub struct Packet {
    pub bytes: Vec<u8>,
    pub key: bool,
}

impl FrameEncoder {
    pub fn new() -> Self {
        Self {
            stream: random_nonzero(),
            next: 0,
            source: None,
            previous: Vec::new(),
            last_key: None,
        }
    }

    pub fn reconnect(&mut self) {
        let prior = self.stream;
        while self.stream == prior {
            self.stream = random_nonzero();
        }
        self.next = 0;
        self.source = None;
        self.previous.clear();
        self.last_key = None;
    }

    pub fn key_due(&self) -> Instant {
        self.last_key
            .map_or_else(Instant::now, |last| last + KEY_INTERVAL)
    }

    pub fn prepare(&mut self, frame: &Frame, now: Instant) -> Option<Packet> {
        let source = (frame.geometry, frame.source);
        if self.source.is_some_and(|previous| previous != source) {
            self.reconnect();
        }
        self.source = Some(source);
        let require_key = self.previous.is_empty() || now >= self.key_due();
        if !require_key && self.previous == frame.pixels {
            return None;
        }
        let compressed_key = compress(&frame.pixels);
        let (mut kind, mut payload) = if compressed_key.len() < frame.pixels.len() {
            (1, compressed_key.as_slice())
        } else {
            (0, frame.pixels.as_slice())
        };
        let delta;
        if !require_key {
            let xor: Vec<_> = self
                .previous
                .iter()
                .zip(&frame.pixels)
                .map(|(a, b)| a ^ b)
                .collect();
            delta = compress(&xor);
            if delta.len() < payload.len() {
                kind = 2;
                payload = &delta;
            }
        }
        let mut bytes = Vec::with_capacity(18 + payload.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&[kind, 0]);
        bytes.extend_from_slice(&frame.geometry.width.to_le_bytes());
        bytes.extend_from_slice(&frame.geometry.height.to_le_bytes());
        bytes.extend_from_slice(&self.stream.to_le_bytes());
        bytes.extend_from_slice(&self.next.to_le_bytes());
        bytes.extend_from_slice(payload);
        Some(Packet {
            bytes,
            key: kind != 2,
        })
    }

    pub fn commit(&mut self, frame: &Frame, key: bool, now: Instant) {
        self.previous.clone_from(&frame.pixels);
        self.next = self.next.wrapping_add(1);
        if key {
            self.last_key = Some(now);
        }
    }
}

fn random_nonzero() -> u32 {
    loop {
        let stream = random::<u32>();
        if stream != 0 {
            return stream;
        }
    }
}

fn run(input: &[u8]) -> usize {
    input
        .iter()
        .take(65)
        .take_while(|byte| **byte == input[0])
        .count()
}

fn compress(input: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < input.len() {
        let count = run(&input[at..]);
        if input[at] == 0 {
            let count = count.min(64);
            result.push(128 + (count - 1) as u8);
            at += count;
        } else if count >= 3 {
            result.extend_from_slice(&[192 + (count - 2) as u8, input[at]]);
            at += count;
        } else {
            let start = at;
            at += 1;
            while at < input.len() && at - start < 128 && input[at] != 0 && run(&input[at..]) < 3 {
                at += 1;
            }
            result.push((at - start - 1) as u8);
            result.extend_from_slice(&input[start..at]);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_page_major_vertical_bits_and_ceil_height() {
        let geometry = Geometry {
            width: 3,
            height: 9,
        };
        let mut bytes = vec![0; geometry.packed_len()];
        geometry.pixel(&mut bytes, 1, 7, true);
        geometry.pixel(&mut bytes, 1, 8, true);
        assert_eq!(bytes, [0, 128, 0, 0, 1, 0]);
    }

    #[test]
    fn key_delta_periodic_key_and_source_reset() {
        let now = Instant::now();
        let mut encoder = FrameEncoder::new();
        let mut frame = Frame {
            geometry: Geometry {
                width: 8,
                height: 8,
            },
            source: 1,
            pixels: (1..=8).collect(),
        };
        let first = encoder.prepare(&frame, now).unwrap();
        assert_eq!(&first.bytes[..10], b"PUF1\0\0\x08\0\x08\0");
        assert_eq!(&first.bytes[14..18], &[0; 4]);
        encoder.commit(&frame, first.key, now);
        assert!(encoder.prepare(&frame, now).is_none());
        frame.pixels[3] ^= 3;
        let delta = encoder.prepare(&frame, now).unwrap();
        assert_eq!(delta.bytes[4], 2);
        assert_eq!(&delta.bytes[18..], &[130, 0, 3, 131]);
        encoder.commit(&frame, delta.key, now);
        let periodic = encoder.prepare(&frame, now + KEY_INTERVAL).unwrap();
        assert_eq!(periodic.bytes[4], 0);
        frame.source += 1;
        let next = encoder.prepare(&frame, now).unwrap();
        assert_ne!(&first.bytes[10..14], &next.bytes[10..14]);
        assert_eq!(&next.bytes[14..18], &[0; 4]);
    }

    #[test]
    fn caps_run_and_literal_lengths() {
        assert_eq!(compress(&[0; 65]), [191, 128]);
        assert_eq!(compress(&[42; 65]), [255, 42]);
    }

    #[test]
    fn sh1106_fixture_uses_the_same_key_delta_and_sequence_wrap() {
        let now = Instant::now();
        let mut encoder = FrameEncoder::new();
        encoder.stream = 1;
        encoder.next = u32::MAX - 1;
        let mut frame = Frame {
            geometry: Geometry {
                width: 8,
                height: 8,
            },
            source: 1,
            pixels: vec![1, 1, 0, 0, 0, 0, 0x10, 0x20],
        };
        let key = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            key.bytes,
            b"PUF1\x01\0\x08\0\x08\0\x01\0\0\0\xfe\xff\xff\xff\x01\x01\x01\x83\x01\x10\x20"
        );
        encoder.commit(&frame, key.key, now);
        frame.pixels[1] = 0x81;
        let delta = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            delta.bytes,
            b"PUF1\x02\0\x08\0\x08\0\x01\0\0\0\xff\xff\xff\xff\x80\0\x80\x85"
        );
        encoder.commit(&frame, delta.key, now);
        frame.pixels[2] = 4;
        let wrap = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            wrap.bytes,
            b"PUF1\x02\0\x08\0\x08\0\x01\0\0\0\0\0\0\0\x81\0\x04\x84"
        );
    }
}
