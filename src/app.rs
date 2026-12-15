use crate::{
    config::Config,
    frame::Frame,
    media::{Catalog, Decoder, Status},
    ui::Canvas,
};
use rand::seq::SliceRandom;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::error::TryRecvError;

#[derive(Clone, Copy)]
pub enum Action {
    One,
    Double,
    Long,
    Right,
    Left,
}

impl Action {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        Some(match bytes {
            b"One" => Self::One,
            b"Double" => Self::Double,
            b"Long" => Self::Long,
            b"Right" => Self::Right,
            b"Left" => Self::Left,
            _ => return None,
        })
    }
}

#[derive(Clone)]
enum Page {
    Splash,
    Main(usize),
    Library { directory: PathBuf, selected: usize },
    Details { path: PathBuf, selected: usize },
    Actions(usize),
}

struct Playback {
    files: Vec<PathBuf>,
    current: usize,
    random: bool,
    position: f64,
    decoder: Option<Decoder>,
    last_frame: Option<Vec<u8>>,
    paused: bool,
    failed: usize,
    overlay: Option<(String, Instant)>,
}

impl Playback {
    fn new(mut files: Vec<PathBuf>, random: bool) -> Self {
        if random {
            files.shuffle(&mut rand::rng());
        }
        Self {
            files,
            current: 0,
            random,
            position: 0.0,
            decoder: None,
            last_frame: None,
            paused: false,
            failed: 0,
            overlay: None,
        }
    }

    fn restart(&mut self) {
        self.decoder = None;
        self.last_frame = None;
    }

    fn advance(&mut self) {
        self.current += 1;
        if self.current == self.files.len() {
            self.current = 0;
            if self.random {
                self.files.shuffle(&mut rand::rng());
            }
        }
        self.position = 0.0;
        self.restart();
    }

    fn current_path(&self) -> &Path {
        &self.files[self.current]
    }
}

pub struct App {
    pub config: Config,
    catalog: Arc<Catalog>,
    page: Page,
    playing: Option<Playback>,
    source: u64,
    dirty: bool,
    message: Option<(&'static str, Instant)>,
}

impl App {
    pub fn new(config: Config, catalog: Arc<Catalog>) -> Self {
        Self {
            config,
            catalog,
            page: Page::Splash,
            playing: None,
            source: 1,
            dirty: true,
            message: None,
        }
    }

    pub fn replace_catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = catalog;
        self.dirty = true;
    }

    pub fn reconfigure(&mut self, config: Config) {
        if self.config.root != config.root {
            self.playing = None;
            self.page = Page::Main(0);
        } else if (self.config.geometry != config.geometry
            || self.config.video_fps != config.video_fps)
            && let Some(playing) = &mut self.playing
        {
            playing.restart();
        }
        self.config = config;
        self.discontinuity();
    }

    pub fn fps(&self) -> u32 {
        if self.playing.as_ref().is_some_and(|playing| !playing.paused) {
            self.config.video_fps
        } else {
            self.config.ui_fps
        }
    }

    fn discontinuity(&mut self) {
        self.source = self.source.wrapping_add(1);
        self.dirty = true;
    }

    fn show(&mut self, message: &'static str) {
        self.message = Some((message, Instant::now() + Duration::from_secs(1)));
        self.discontinuity();
    }

    fn entries(&self, directory: &Path) -> Vec<(&PathBuf, bool)> {
        self.catalog
            .dirs
            .iter()
            .filter(|path| path.parent() == Some(directory))
            .map(|path| (path, true))
            .chain(
                self.catalog
                    .videos
                    .keys()
                    .filter(|path| path.parent() == Some(directory))
                    .map(|path| (path, false)),
            )
            .collect()
    }

    fn playlist(&self, directory: Option<&Path>) -> Vec<PathBuf> {
        self.catalog
            .videos
            .iter()
            .filter(|(path, video)| {
                matches!(video.status, Status::Ready(_))
                    && directory.is_none_or(|dir| path.parent() == Some(dir))
            })
            .map(|(path, _)| path.clone())
            .collect()
    }

    fn start(&mut self, files: Vec<PathBuf>, random: bool) {
        if files.is_empty() {
            self.show("НЕТ ГОТОВЫХ ВИДЕО");
        } else {
            self.playing = Some(Playback::new(files, random));
            self.discontinuity();
        }
    }

    pub fn action(&mut self, action: Action) -> bool {
        self.dirty = true;
        if self.message.is_some() {
            return false;
        }
        if let Some(playing) = &mut self.playing {
            match action {
                Action::Long => {
                    self.playing = None;
                    self.discontinuity();
                }
                Action::One => playing.paused = !playing.paused,
                Action::Left | Action::Right => {
                    let seconds = f64::from(self.config.seek_seconds);
                    let forward = matches!(action, Action::Right);
                    let position = if forward {
                        playing.position + seconds
                    } else {
                        (playing.position - seconds).max(0.0)
                    };
                    let duration = self.catalog.videos.get(playing.current_path()).and_then(
                        |video| match video.status {
                            Status::Ready(info) => info.duration,
                            _ => None,
                        },
                    );
                    if duration.is_some_and(|end| position >= end) {
                        playing.advance();
                    } else {
                        playing.position = position;
                        playing.restart();
                    }
                    playing.overlay = Some((
                        format!(
                            "{}{}",
                            if forward { '+' } else { '-' },
                            self.config.seek_seconds
                        ),
                        Instant::now() + Duration::from_millis(500),
                    ));
                    self.discontinuity();
                }
                Action::Double => {}
            }
            return false;
        }
        match self.page.clone() {
            Page::Splash => self.page = Page::Main(0),
            Page::Main(selected) => match action {
                Action::Left | Action::Right => self.page = Page::Main(turn(selected, 3, action)),
                Action::Long => self.page = Page::Splash,
                Action::One => match selected {
                    0 => {
                        self.page = Page::Library {
                            directory: PathBuf::new(),
                            selected: 0,
                        }
                    }
                    1 => self.start(self.playlist(None), true),
                    _ => self.page = Page::Actions(0),
                },
                Action::Double => {}
            },
            Page::Library {
                directory,
                selected,
            } => {
                let entries = self.entries(&directory);
                let selected = selected.min(entries.len().saturating_sub(1));
                match action {
                    Action::Left | Action::Right => {
                        self.page = Page::Library {
                            directory,
                            selected: turn(selected, entries.len(), action),
                        }
                    }
                    Action::Long => {
                        self.page = match directory.parent() {
                            Some(parent) => Page::Library {
                                directory: parent.to_owned(),
                                selected: 0,
                            },
                            None => Page::Main(0),
                        }
                    }
                    Action::One | Action::Double => {
                        if let Some((path, folder)) = entries
                            .get(selected)
                            .map(|(path, folder)| ((*path).clone(), *folder))
                        {
                            match (action, folder) {
                                (Action::One, true) => {
                                    self.page = Page::Library {
                                        directory: path,
                                        selected: 0,
                                    }
                                }
                                (Action::Double, true) => {
                                    self.start(self.playlist(Some(&path)), false)
                                }
                                (Action::Double, false) => {
                                    self.page = Page::Details { path, selected }
                                }
                                (Action::One, false) => {
                                    if self.catalog.videos.get(&path).is_some_and(|entry| {
                                        matches!(entry.status, Status::Ready(_))
                                    }) {
                                        self.start(vec![path], false);
                                    } else {
                                        self.show("НЕДОСТУПНО");
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }
            }
            Page::Details { path, selected } => match action {
                Action::Long => {
                    self.page = Page::Library {
                        directory: path.parent().unwrap_or_else(|| Path::new("")).to_owned(),
                        selected,
                    }
                }
                Action::One
                    if !self
                        .catalog
                        .videos
                        .get(&path)
                        .is_some_and(|entry| matches!(entry.status, Status::Ready(_))) =>
                {
                    return true;
                }
                _ => {}
            },
            Page::Actions(selected) => match action {
                Action::Left | Action::Right => {
                    self.page = Page::Actions(turn(selected, 2, action))
                }
                Action::Long => self.page = Page::Main(2),
                Action::One if selected == 0 => {
                    self.show("ОБНОВЛЕНИЕ СПИСКА");
                    return true;
                }
                Action::One => self.page = Page::Splash,
                Action::Double => {}
            },
        }
        false
    }

    pub fn frame(&mut self) -> Option<Frame> {
        let now = Instant::now();
        let geometry = self.config.geometry;
        if self.message.is_some_and(|(_, until)| now >= until) {
            self.message = None;
            self.discontinuity();
        }
        if self.message.is_none()
            && let Some(playing) = &mut self.playing
        {
            let mut changed = self.dirty;
            if playing
                .overlay
                .as_ref()
                .is_some_and(|(_, until)| now >= *until)
            {
                playing.overlay = None;
                changed = true;
            }
            if !playing.paused || playing.last_frame.is_none() {
                if playing.decoder.is_none() {
                    playing.decoder = Some(Decoder::start(
                        self.config.root.join(playing.current_path()),
                        playing.position,
                        geometry,
                        self.config.video_fps,
                    ));
                }
                match playing
                    .decoder
                    .as_mut()
                    .expect("active decoder")
                    .frames
                    .try_recv()
                {
                    Ok(Ok(frame)) => {
                        if !playing.paused {
                            playing.position += 1.0 / f64::from(self.config.video_fps);
                        }
                        playing.last_frame = Some(frame);
                        playing.failed = 0;
                        changed = true;
                    }
                    Err(TryRecvError::Empty) => {}
                    Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                        playing.failed += usize::from(playing.last_frame.is_none());
                        if playing.failed == playing.files.len() {
                            self.playing = None;
                            self.show("НЕТ ДАННЫХ");
                        } else {
                            playing.advance();
                            self.discontinuity();
                        }
                        return None;
                    }
                }
            }
            if let Some(previous) = &playing.last_frame {
                if !changed {
                    return None;
                }
                let mut pixels = previous.clone();
                let mut canvas = Canvas {
                    geometry,
                    pixels: &mut pixels,
                };
                if let Some((text, _)) = &playing.overlay {
                    canvas.overlay(text);
                } else if playing.paused {
                    canvas.overlay("||");
                }
                self.dirty = false;
                return Some(Frame {
                    pixels,
                    geometry,
                    source: self.source,
                });
            }
            if !self.dirty {
                return None;
            }
        }
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let mut pixels = vec![0; geometry.packed_len()];
        let mut canvas = Canvas {
            geometry,
            pixels: &mut pixels,
        };
        self.render_ui(&mut canvas);
        Some(Frame {
            pixels,
            geometry,
            source: self.source,
        })
    }

    fn render_ui(&self, canvas: &mut Canvas<'_>) {
        let geometry = self.config.geometry;
        if let Some((message, _)) = self.message {
            canvas.center(message, usize::from(geometry.height).saturating_sub(7) / 2);
            return;
        }
        if self.playing.is_some() {
            canvas.center(
                "ЗАГРУЗКА",
                usize::from(geometry.height).saturating_sub(7) / 2,
            );
            return;
        }
        match &self.page {
            Page::Splash => {
                let version = format!("V{}", env!("CARGO_PKG_VERSION"));
                let fps = format!("FPS: {}", self.config.video_fps);
                if canvas.splash_logo() {
                    canvas.text(72, 4, "PEPEUNIT", true);
                    canvas.text(72, 16, "STREAM", true);
                    canvas.text(72, 30, &version, true);
                    canvas.text(72, 40, &fps, true);
                    canvas.text(72, 52, "AGPL V3", true);
                } else {
                    canvas.center("PEPEUNIT STREAM", 4);
                    canvas.center(&version, 16);
                    canvas.center(&fps, 28);
                    canvas.center("AGPL V3", 40);
                }
            }
            Page::Main(selected) => canvas.menu(
                "МЕНЮ",
                &["БИБЛИОТЕКА".into(), "РАНДОМ".into(), "ДЕЙСТВИЯ".into()],
                *selected,
                self.config.items_per_page,
            ),
            Page::Actions(selected) => canvas.menu(
                "ДЕЙСТВИЯ",
                &["ОБНОВИТЬ СПИСОК".into(), "ИНФОРМАЦИЯ".into()],
                *selected,
                self.config.items_per_page,
            ),
            Page::Library {
                directory,
                selected,
            } => {
                let rows: Vec<_> = self
                    .entries(directory)
                    .into_iter()
                    .map(|(path, folder)| {
                        let name = label(path);
                        if folder {
                            return format!("[{name}]");
                        }
                        let status = self.catalog.videos[path].status;
                        format!(
                            "{} {name}",
                            match status {
                                Status::Ready(info) if info.duration.is_none() => "!",
                                Status::Ready(_) => "+",
                                Status::Pending => ".",
                                Status::Error => "-",
                            }
                        )
                    })
                    .collect();
                let title = if directory.as_os_str().is_empty() {
                    "БИБЛИОТЕКА".into()
                } else {
                    label(directory)
                };
                canvas.menu(&title, &rows, *selected, self.config.items_per_page);
                if rows.is_empty() {
                    canvas.text(2, 12, "НЕТ ВИДЕО", true);
                }
            }
            Page::Details { path, .. } => {
                canvas.title(&label(path));
                match self.catalog.videos.get(path).map(|entry| entry.status) {
                    Some(Status::Ready(info)) => {
                        let status = if info.duration.is_some() {
                            "ГОТОВО"
                        } else {
                            "НЕТ ДЛИТЕЛЬНОСТИ"
                        };
                        canvas.text(2, 12, status, true);
                        canvas.text(2, 23, &format!("{}X{}", info.width, info.height), true);
                        if let Some(secs) = info.duration {
                            canvas.text(2, 34, &format!("{:.0} СЕК", secs), true);
                        }
                    }
                    Some(Status::Pending) => canvas.text(2, 12, "ОЖИДАНИЕ", true),
                    _ => canvas.text(2, 12, "ОШИБКА", true),
                }
                canvas.text(2, 45, &format!("FPS: {}", self.config.video_fps), true);
            }
        }
    }
}

fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn turn(selected: usize, total: usize, action: Action) -> usize {
    if total == 0 {
        return 0;
    }
    let step = if matches!(action, Action::Left) {
        1
    } else {
        total - 1
    };
    (selected + step) % total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_encoder_wire_and_wraparound() {
        assert!(matches!(Action::parse(b"Double"), Some(Action::Double)));
        assert!(Action::parse(b"Double\n").is_none());
        assert_eq!(turn(0, 3, Action::Right), 2);
        assert_eq!(turn(2, 3, Action::Left), 0);
    }
}
