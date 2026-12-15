use rand::random;
use std::time::{Duration, Instant};

const MAGIC: &[u8; 4] = b"PUF2";
const IDLE_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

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
    pub fps: u8,
}

pub struct FrameEncoder {
    stream: u32,
    next: u32,
    source: Option<(Geometry, u64, u8)>,
    previous: Vec<u8>,
    last_publish: Option<Instant>,
}

impl FrameEncoder {
    pub fn new() -> Self {
        Self {
            stream: random_nonzero(),
            next: 0,
            source: None,
            previous: Vec::new(),
            last_publish: None,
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
        self.last_publish = None;
    }

    pub fn refresh_at(&self) -> Option<Instant> {
        self.last_publish.map(|last| last + IDLE_REFRESH_INTERVAL)
    }

    pub fn prepare(&mut self, frame: &Frame, now: Instant) -> Option<Vec<u8>> {
        let source = (frame.geometry, frame.source, frame.fps);
        if self.source.is_some_and(|previous| previous != source) {
            self.reconnect();
        }
        self.source = Some(source);
        let refresh_due = self.refresh_at().is_some_and(|at| now >= at);
        if !refresh_due && self.previous == frame.pixels {
            return None;
        }
        let compressed = compress(&frame.pixels);
        let (kind, payload) = if compressed.len() < frame.pixels.len() {
            (1, compressed.as_slice())
        } else {
            (0, frame.pixels.as_slice())
        };
        let mut bytes = Vec::with_capacity(18 + payload.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&[kind, frame.fps]);
        bytes.extend_from_slice(&frame.geometry.width.to_le_bytes());
        bytes.extend_from_slice(&frame.geometry.height.to_le_bytes());
        bytes.extend_from_slice(&self.stream.to_le_bytes());
        bytes.extend_from_slice(&self.next.to_le_bytes());
        bytes.extend_from_slice(payload);
        Some(bytes)
    }

    pub fn commit(&mut self, frame: &Frame, now: Instant) {
        self.previous.clone_from(&frame.pixels);
        self.next = self.next.wrapping_add(1);
        self.last_publish = Some(now);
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
    fn changing_frames_delay_refresh_and_static_playback_repeats_after_a_second() {
        let now = Instant::now();
        let mut encoder = FrameEncoder::new();
        let mut frame = Frame {
            geometry: Geometry {
                width: 8,
                height: 8,
            },
            source: 1,
            pixels: (1..=8).collect(),
            fps: 20,
        };
        let first = encoder.prepare(&frame, now).unwrap();
        assert_eq!(&first[..10], b"PUF2\0\x14\x08\0\x08\0");
        assert_eq!(&first[14..18], &[0; 4]);
        encoder.commit(&frame, now);
        assert!(encoder.prepare(&frame, now).is_none());
        let next_motion = now + Duration::from_millis(50);
        frame.pixels[0] = 9;
        assert!(encoder.prepare(&frame, next_motion).is_some());
        encoder.commit(&frame, next_motion);
        assert!(
            encoder
                .prepare(&frame, now + IDLE_REFRESH_INTERVAL)
                .is_none()
        );
        let idle_time = next_motion + IDLE_REFRESH_INTERVAL;
        assert_eq!(encoder.refresh_at(), Some(idle_time));
        let idle = encoder.prepare(&frame, idle_time).unwrap();
        assert_eq!(&idle[18..], &frame.pixels);
        encoder.commit(&frame, idle_time);
        assert!(encoder.prepare(&frame, idle_time).is_none());
        frame.source += 1;
        let next = encoder.prepare(&frame, idle_time).unwrap();
        assert_ne!(&first[10..14], &next[10..14]);
        assert_eq!(&next[14..18], &[0; 4]);
    }

    #[test]
    fn caps_run_and_literal_lengths() {
        assert_eq!(compress(&[0; 65]), [191, 128]);
        assert_eq!(compress(&[42; 65]), [255, 42]);
    }

    #[test]
    fn sh1106_fixture_encodes_independent_frames_and_wraps_sequence() {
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
            fps: 20,
        };
        let first = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            first,
            b"PUF2\x01\x14\x08\0\x08\0\x01\0\0\0\xfe\xff\xff\xff\x01\x01\x01\x83\x01\x10\x20"
        );
        encoder.commit(&frame, now);
        frame.pixels[1] = 0x81;
        let second = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            second,
            b"PUF2\x01\x14\x08\0\x08\0\x01\0\0\0\xff\xff\xff\xff\x01\x01\x81\x83\x01\x10\x20"
        );
        encoder.commit(&frame, now);
        frame.pixels[2] = 4;
        let wrap = encoder.prepare(&frame, now).unwrap();
        assert_eq!(
            wrap,
            b"PUF2\x00\x14\x08\0\x08\0\x01\0\0\0\0\0\0\0\x01\x81\x04\0\0\0\x10\x20"
        );
    }

    #[test]
    fn maximum_geometry_and_fps_fit_the_wire_limit() {
        let geometry = Geometry {
            width: 256,
            height: 128,
        };
        let frame = Frame {
            geometry,
            source: 1,
            pixels: (0..geometry.packed_len())
                .map(|i| (i % 251) as u8 + 1)
                .collect(),
            fps: 60,
        };
        let packet = FrameEncoder::new().prepare(&frame, Instant::now()).unwrap();
        assert_eq!(packet.len(), 4114);
        assert_eq!(&packet[..10], b"PUF2\x00\x3c\0\x01\x80\0");
        assert_eq!(&packet[18..], &frame.pixels);
    }
}
