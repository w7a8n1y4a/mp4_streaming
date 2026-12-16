use crate::{frame::Geometry, runtime::MediaTools};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{mpsc, watch},
    task::JoinHandle,
    time::timeout,
};

const MAX_LIBRARY_ENTRIES: usize = 4096;
const MAX_DEPTH: usize = 32;
const MAX_SOURCE_PIXELS: u64 = 16 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const DECODE_TIMEOUT: Duration = Duration::from_secs(15);
const RESCAN_INTERVAL: Duration = Duration::from_secs(2);
const DECODE_BUFFER_FRAMES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Pending,
    Ready(VideoInfo),
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Fingerprint {
    size: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    fingerprint: Fingerprint,
    pub status: Status,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub dirs: BTreeSet<PathBuf>,
    pub videos: BTreeMap<PathBuf, Video>,
}

fn discover(root: &Path) -> Catalog {
    let mut result = Catalog::default();
    let mut pending = vec![(PathBuf::new(), 0)];
    let mut inspected = 0;
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(root.join(&dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            inspected += 1;
            if inspected > MAX_LIBRARY_ENTRIES {
                return result;
            }
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = dir.join(entry.file_name());
            if kind.is_dir() {
                result.dirs.insert(path.clone());
                if depth < MAX_DEPTH {
                    pending.push((path, depth + 1));
                }
            } else if kind.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
                && let Ok(metadata) = entry.metadata()
            {
                result.videos.insert(
                    path,
                    Video {
                        fingerprint: Fingerprint {
                            size: metadata.len(),
                            modified: metadata.modified().ok(),
                        },
                        status: Status::Pending,
                    },
                );
            }
        }
    }
    result
}

pub async fn index(
    root: PathBuf,
    tools: Arc<MediaTools>,
    mut refresh: watch::Receiver<u64>,
    update: watch::Sender<Arc<Catalog>>,
) {
    refresh.borrow_and_update();
    let mut catalog = Catalog::default();
    let mut force = false;
    'scan: loop {
        let path = root.clone();
        let Ok(mut scanned) = tokio::task::spawn_blocking(move || {
            let _ = fs::create_dir_all(&path);
            discover(&path)
        })
        .await
        else {
            return;
        };
        for (path, video) in &mut scanned.videos {
            if let Some(previous) = catalog.videos.get(path)
                && previous.fingerprint == video.fingerprint
                && !(force && previous.status == Status::Error)
            {
                video.status = previous.status;
            }
        }
        if catalog != scanned {
            update.send_replace(Arc::new(scanned.clone()));
        }
        catalog = scanned;
        let mut last_view = std::time::Instant::now();
        let paths: Vec<_> = catalog
            .videos
            .iter()
            .filter(|(_, video)| matches!(video.status, Status::Pending))
            .map(|(path, _)| path.clone())
            .collect();
        if !paths.is_empty() {
            for path in paths {
                let source = root.join(&path);
                let status = tokio::select! {
                    result = probe(&source, &tools) => match result {
                        Ok(info) => Status::Ready(info),
                        Err(error) => {
                            eprintln!("ffprobe failed for {}: {error}", source.display());
                            Status::Error
                        }
                    },
                    change = refresh.changed() => {
                        if change.is_err() { return; }
                        force = true;
                        continue 'scan;
                    }
                };
                catalog.videos.get_mut(&path).expect("indexed video").status = status;
                if last_view.elapsed() >= Duration::from_millis(500) {
                    update.send_replace(Arc::new(catalog.clone()));
                    last_view = std::time::Instant::now();
                }
            }
            update.send_replace(Arc::new(catalog.clone()));
        }
        force = tokio::select! {
            result = refresh.changed() => if result.is_ok() { true } else { return },
            _ = tokio::time::sleep(RESCAN_INTERVAL) => false,
        };
    }
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Format,
}
#[derive(Deserialize)]
struct Stream {
    width: u32,
    height: u32,
}
#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}

async fn probe(path: &Path, tools: &MediaTools) -> io::Result<VideoInfo> {
    const LIMIT: usize = 4096;
    timeout(PROBE_TIMEOUT, async {
        let mut child = Command::new(&tools.ffprobe)
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                "mov",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height:format=duration",
                "-of",
                "json",
                "-i",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut json = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("ffprobe output unavailable"))?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut json)
            .await?;
        if json.len() > LIMIT {
            return Err(io::Error::other("ffprobe output exceeded the size limit"));
        }
        let status = child.wait().await?;
        if !status.success() {
            return Err(io::Error::other(format!("ffprobe exited with {status}")));
        }
        let result: Probe = serde_json::from_slice(&json)?;
        let stream = result
            .streams
            .first()
            .ok_or_else(|| io::Error::other("file has no video stream"))?;
        let pixels = u64::from(stream.width) * u64::from(stream.height);
        if pixels == 0 || pixels > MAX_SOURCE_PIXELS {
            return Err(io::Error::other(format!(
                "unsupported video dimensions {}x{}",
                stream.width, stream.height
            )));
        }
        let duration = result
            .format
            .duration
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0);
        Ok(VideoInfo {
            width: stream.width,
            height: stream.height,
            duration,
        })
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "ffprobe timed out"))?
}

pub struct Decoder {
    task: JoinHandle<()>,
    pub frames: mpsc::Receiver<io::Result<Vec<u8>>>,
}

impl Decoder {
    pub fn start(
        path: PathBuf,
        seek: f64,
        geometry: Geometry,
        fps: u32,
        tools: Arc<MediaTools>,
    ) -> Self {
        let (deliver, frames) = mpsc::channel(DECODE_BUFFER_FRAMES);
        let task = tokio::spawn(async move {
            if let Err(error) = decode(&path, seek, geometry, fps, &tools, &deliver).await {
                eprintln!("ffmpeg failed for {}: {error}", path.display());
                let _ = deliver.send(Err(error)).await;
            }
        });
        Self { task, frames }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn decode(
    path: &Path,
    seek: f64,
    geometry: Geometry,
    fps: u32,
    tools: &MediaTools,
    deliver: &mpsc::Sender<io::Result<Vec<u8>>>,
) -> io::Result<()> {
    let filter = format!(
        "fps={fps},scale={}:{}:flags=area,format=gray",
        geometry.width, geometry.height
    );
    let mut child = Command::new(&tools.ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-max_pixels",
            &MAX_SOURCE_PIXELS.to_string(),
            "-ss",
            &format!("{seek:.3}"),
            "-protocol_whitelist",
            "file,pipe",
            "-f",
            "mov",
            "-i",
        ])
        .arg(path)
        .args([
            "-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter, "-c:v", "rawvideo", "-threads",
            "1", "-pix_fmt", "gray", "-f", "rawvideo", "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("FFmpeg output unavailable"))?;
    let mut gray = vec![0; geometry.pixel_len()];
    let mut errors = vec![0; (usize::from(geometry.width) + 2) * 2];
    loop {
        let permit = match deliver.reserve().await {
            Ok(permit) => permit,
            Err(_) => return Ok(()),
        };
        match timeout(DECODE_TIMEOUT, stdout.read_exact(&mut gray)).await {
            Ok(Ok(_)) => permit.send(Ok(dither(&gray, geometry, &mut errors))),
            Ok(Err(error)) if error.kind() == io::ErrorKind::UnexpectedEof => break,
            Ok(Err(error)) => return Err(error),
            Err(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "FFmpeg frame timed out",
                ));
            }
        }
    }
    let status = timeout(DECODE_TIMEOUT, child.wait())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "FFmpeg did not finish"))??;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("ffmpeg exited with {status}")))
    }
}

fn dither(gray: &[u8], geometry: Geometry, errors: &mut [i32]) -> Vec<u8> {
    let width = usize::from(geometry.width);
    let height = usize::from(geometry.height);
    errors.fill(0);
    let (mut current, mut next) = errors.split_at_mut(width + 2);
    let mut result = vec![0; geometry.packed_len()];
    let contrast = contrast_curve(gray);
    let pixel = |offset: usize| contrast[gray[offset] as usize];
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let mut level = pixel(at);
            if x >= 2 && y >= 2 && x + 2 < width && y + 2 < height {
                let near = (4 * level
                    + pixel(at - 1)
                    + pixel(at + 1)
                    + pixel(at - width)
                    + pixel(at + width))
                    / 8;
                let far =
                    (pixel(at - 2) + pixel(at + 2) + pixel(at - 2 * width) + pixel(at + 2 * width))
                        / 4;
                level = (level + (near - far).max(0) * 3 / 2).min(255);
            }
            let old = (level * 16 + current[x + 1]).clamp(0, 255 * 16);
            let lit = old >= 128 * 16;
            if lit && x != 0 && y != 0 && x + 1 != width && y + 1 != height {
                geometry.pixel(&mut result, x, y, true);
            }
            let error = old - if lit { 255 * 16 } else { 0 };
            current[x + 2] += error * 7 / 16;
            next[x] += error * 3 / 16;
            next[x + 1] += error * 5 / 16;
            next[x + 2] += error / 16;
        }
        current.fill(0);
        std::mem::swap(&mut current, &mut next);
    }
    result
}

fn contrast_curve(gray: &[u8]) -> [i32; 256] {
    let mut histogram = [0; 256];
    for &sample in gray {
        histogram[sample as usize] += 1;
    }
    let clip = gray.len() * 3 / 100;
    let mut dark = 0;
    let mut light = 0;
    let mut low = None;
    let mut high = None;
    for index in 0..256 {
        dark += histogram[index];
        light += histogram[255 - index];
        if dark > clip && low.is_none() {
            low = Some(index as i32);
        }
        if light > clip && high.is_none() {
            high = Some((255 - index) as i32);
        }
    }
    let low = low.unwrap_or(0);
    let span = high.unwrap_or(255) - low;
    std::array::from_fn(|index| {
        let level = index as i32;
        if span >= 16 {
            ((level - low) * 255 / span).clamp(0, 255)
        } else {
            level
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_preserves_white_interiors_and_blacks_out_edges() {
        let geometry = Geometry {
            width: 4,
            height: 5,
        };
        let result = dither(&[255; 20], geometry, &mut [0; 12]);
        assert_eq!(result, [0, 14, 14, 0]);
    }

    #[tokio::test]
    #[cfg_attr(
        not(feature = "portable"),
        ignore = "requires ffmpeg and ffprobe on PATH"
    )]
    async fn opens_and_seeks_a_real_mp4_without_a_disk_cache() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.mp4");
        fs::write(&path, include_bytes!("../assets/playback-test.mp4")).unwrap();
        let tools = Arc::new(MediaTools::load().unwrap());
        #[cfg(feature = "portable")]
        assert!(tools.ffprobe.is_absolute() && tools.ffmpeg.is_absolute());
        let info = probe(&path, &tools).await.unwrap();
        assert_eq!(
            (info.width, info.height, info.duration),
            (64, 48, Some(2.0))
        );
        let geometry = Geometry {
            width: 32,
            height: 25,
        };
        let mut decode = Decoder::start(path, 1.0, geometry, 20, tools);
        let frame = timeout(Duration::from_secs(5), decode.frames.recv())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(frame.len(), geometry.packed_len());
        assert!(frame.contains(&255));
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    }
}
