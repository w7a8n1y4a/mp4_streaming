use crate::{
    config::Config,
    frame::Frame,
    media::{Catalog, Decoder, Status},
    runtime::MediaTools,
    ui::{Canvas, Icon},
};
use rand::seq::SliceRandom;
use std::{
    collections::BTreeSet,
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

#[derive(Clone, PartialEq)]
enum Playlist {
    Single,
    Directory(PathBuf),
    Shuffle,
}

struct SeekHint {
    seconds: i64,
    resume_at: Instant,
    hide_at: Instant,
}

const SEEK_SETTLE: Duration = Duration::from_millis(80);
const SEEK_HINT_DURATION: Duration = Duration::from_millis(500);

struct Playback {
    files: Vec<PathBuf>,
    current: usize,
    playlist: Playlist,
    position: f64,
    decoder: Option<Decoder>,
    next_decoder: Option<(PathBuf, Decoder)>,
    last_frame: Option<Vec<u8>>,
    paused: bool,
    failed: usize,
    waiting_for_frame: bool,
    seek_hint: Option<SeekHint>,
}

impl Playback {
    fn new(mut files: Vec<PathBuf>, playlist: Playlist) -> Self {
        if playlist == Playlist::Shuffle {
            files.shuffle(&mut rand::rng());
        }
        Self {
            files,
            current: 0,
            playlist,
            position: 0.0,
            decoder: None,
            next_decoder: None,
            last_frame: None,
            paused: false,
            failed: 0,
            waiting_for_frame: true,
            seek_hint: None,
        }
    }

    fn restart(&mut self) {
        self.decoder = None;
        self.next_decoder = None;
        self.waiting_for_frame = true;
    }

    fn start_decoder(&mut self, config: &Config, tools: &Arc<MediaTools>) {
        let prepared = self
            .next_decoder
            .take()
            .filter(|(path, _)| self.position == 0.0 && path == self.current_path());
        self.decoder = Some(prepared.map_or_else(
            || {
                Decoder::start(
                    config.root.join(self.current_path()),
                    self.position,
                    config.geometry,
                    config.video_fps,
                    tools.clone(),
                )
            },
            |(_, decoder)| decoder,
        ));
    }

    fn prefill_next(&mut self, config: &Config, tools: &Arc<MediaTools>) {
        if self.next_decoder.is_some() {
            return;
        }
        let path = self
            .files
            .get(self.current + 1)
            .or_else(|| (self.playlist != Playlist::Shuffle).then(|| &self.files[0]));
        if let Some(path) = path {
            let decoder = Decoder::start(
                config.root.join(path),
                0.0,
                config.geometry,
                config.video_fps,
                tools.clone(),
            );
            self.next_decoder = Some((path.clone(), decoder));
        }
    }

    fn advance(&mut self, catalog: &Catalog) -> bool {
        if self.playlist != Playlist::Single && !catalog.videos.contains_key(self.current_path()) {
            if self.files.len() == 1 {
                return false;
            }
            self.files.remove(self.current);
        } else {
            self.current += 1;
        }
        if self.current == self.files.len() {
            self.current = 0;
            if self.playlist == Playlist::Shuffle {
                self.files.shuffle(&mut rand::rng());
            }
        }
        self.position = 0.0;
        self.decoder = None;
        self.waiting_for_frame = true;
        true
    }

    fn current_path(&self) -> &Path {
        &self.files[self.current]
    }

    fn update_playlist(&mut self, mut available: Vec<PathBuf>) {
        let current = self.current_path().to_owned();
        if self.playlist == Playlist::Shuffle {
            let mut available: BTreeSet<_> = available.into_iter().collect();
            self.files
                .retain(|path| available.remove(path) || *path == current);
            let mut additions: Vec<_> = available.into_iter().collect();
            additions.shuffle(&mut rand::rng());
            self.files.extend(additions);
        } else {
            if let Err(at) = available.binary_search(&current) {
                available.insert(at, current.clone());
            }
            self.files = available;
        }
        self.current = self
            .files
            .iter()
            .position(|path| *path == current)
            .expect("Current clip remains in the playlist");
    }

    fn indicate_seek(&mut self, seconds: i64) {
        let now = Instant::now();
        let previous = self
            .seek_hint
            .as_ref()
            .filter(|hint| now < hint.hide_at)
            .map_or(0, |hint| hint.seconds);
        self.seek_hint = Some(SeekHint {
            seconds: previous.saturating_add(seconds),
            resume_at: now + SEEK_SETTLE,
            hide_at: now + SEEK_HINT_DURATION,
        });
    }

    fn overlay(&self) -> Option<String> {
        if let Some(hint) = &self.seek_hint {
            Some(format!("{:+}", hint.seconds))
        } else {
            self.paused.then(|| "||".to_owned())
        }
    }
}

pub struct App {
    pub config: Config,
    tools: Arc<MediaTools>,
    catalog: Arc<Catalog>,
    page: Page,
    playing: Option<Playback>,
    source: u64,
    dirty: bool,
    message: Option<(&'static str, Instant)>,
}

impl App {
    pub fn new(config: Config, catalog: Arc<Catalog>, tools: Arc<MediaTools>) -> Self {
        Self {
            config,
            tools,
            catalog,
            page: Page::Splash,
            playing: None,
            source: 1,
            dirty: true,
            message: None,
        }
    }

    pub fn replace_catalog(&mut self, catalog: Arc<Catalog>) {
        let selected_path = if let Page::Library {
            directory,
            selected,
        } = &self.page
        {
            self.entries(directory)
                .get(*selected)
                .map(|(path, _)| (*path).clone())
        } else {
            None
        };
        self.catalog = catalog;
        if let Page::Library {
            directory,
            selected,
        } = &self.page
        {
            let entries = self.entries(directory);
            let selected = selected_path
                .and_then(|path| entries.iter().position(|(entry, _)| **entry == path))
                .unwrap_or_else(|| (*selected).min(entries.len().saturating_sub(1)));
            self.page = Page::Library {
                directory: directory.clone(),
                selected,
            };
        }
        if let Some(playing) = &mut self.playing {
            let directory = match &playing.playlist {
                Playlist::Single => {
                    self.dirty = true;
                    return;
                }
                Playlist::Directory(directory) => Some(directory.as_path()),
                Playlist::Shuffle => None,
            };
            playing.update_playlist(ready_files(&self.catalog, directory));
        }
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
            playing.last_frame = None;
            playing.seek_hint = None;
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

    fn start(&mut self, files: Vec<PathBuf>, playlist: Playlist) {
        if files.is_empty() {
            self.show("Нет готовых видео");
        } else {
            self.playing = Some(Playback::new(files, playlist));
            self.discontinuity();
        }
    }

    pub fn action(&mut self, action: Action) -> bool {
        self.dirty = true;
        self.message = None;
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
                        if !playing.advance(&self.catalog) {
                            self.playing = None;
                            self.show("Нет готовых видео");
                            return false;
                        }
                    } else {
                        playing.position = position;
                        playing.restart();
                    }
                    playing.indicate_seek(
                        i64::from(self.config.seek_seconds) * if forward { 1 } else { -1 },
                    );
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
                    1 => self.start(ready_files(&self.catalog, None), Playlist::Shuffle),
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
                                (Action::Double, true) => self.start(
                                    ready_files(&self.catalog, Some(&path)),
                                    Playlist::Directory(path),
                                ),
                                (Action::Double, false) => {
                                    self.page = Page::Details { path, selected }
                                }
                                (Action::One, false) => {
                                    if self.catalog.videos.get(&path).is_some_and(|entry| {
                                        matches!(entry.status, Status::Ready(_))
                                    }) {
                                        self.start(vec![path], Playlist::Single);
                                    } else {
                                        self.show("Недоступно");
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
                    self.show("Обновление списка");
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
        let fps = self.fps() as u8;
        if self.message.is_none()
            && let Some(playing) = &mut self.playing
        {
            let mut changed = self.dirty;
            if playing
                .seek_hint
                .as_ref()
                .is_some_and(|hint| now >= hint.hide_at && !playing.waiting_for_frame)
            {
                playing.seek_hint = None;
                changed = true;
            }
            if (!playing.paused || playing.waiting_for_frame)
                && playing
                    .seek_hint
                    .as_ref()
                    .is_none_or(|hint| now >= hint.resume_at)
            {
                if playing.decoder.is_none() {
                    playing.start_decoder(&self.config, &self.tools);
                }
                let frames = &mut playing.decoder.as_mut().expect("active decoder").frames;
                let frame = frames.try_recv();
                let finished_clip = frames.is_closed();
                let empty = frames.is_empty();
                match frame {
                    Ok(Ok(frame)) => {
                        if playing.waiting_for_frame
                            && let Some(hint) = &mut playing.seek_hint
                        {
                            hint.hide_at = now + SEEK_HINT_DURATION;
                        }
                        playing.waiting_for_frame = false;
                        if !playing.paused {
                            playing.position += 1.0 / f64::from(self.config.video_fps);
                        }
                        playing.last_frame = Some(frame);
                        playing.failed = 0;
                        changed = true;
                        if !playing.paused && finished_clip {
                            // Present the buffered tail while the next process starts.
                            playing.prefill_next(&self.config, &self.tools);
                            if empty && playing.advance(&self.catalog) {
                                playing.start_decoder(&self.config, &self.tools);
                            }
                        }
                    }
                    Err(TryRecvError::Empty) => {}
                    Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                        playing.failed += usize::from(playing.waiting_for_frame);
                        if playing.failed >= playing.files.len() || !playing.advance(&self.catalog)
                        {
                            self.playing = None;
                            self.show("Нет данных");
                        } else {
                            playing.start_decoder(&self.config, &self.tools);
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
                if let Some(text) = playing.overlay() {
                    canvas.overlay(&text);
                }
                self.dirty = false;
                return Some(Frame {
                    pixels,
                    geometry,
                    source: self.source,
                    fps,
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
            fps,
        })
    }

    fn render_ui(&self, canvas: &mut Canvas<'_>) {
        let geometry = self.config.geometry;
        if let Some((message, _)) = self.message {
            canvas.center(message, usize::from(geometry.height).saturating_sub(7) / 2);
            return;
        }
        if let Some(playing) = &self.playing {
            if let Some(text) = playing.overlay() {
                canvas.overlay(&text);
            } else {
                canvas.center(
                    "Загрузка",
                    usize::from(geometry.height).saturating_sub(7) / 2,
                );
            }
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
                "Меню",
                &[("Библиотека", None), ("Рандом", None), ("Действия", None)],
                *selected,
                self.config.items_per_page,
            ),
            Page::Actions(selected) => canvas.menu(
                "Действия",
                &[("Обновить список", None), ("Информация", None)],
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
                            return (name, Some(Icon::Folder));
                        }
                        let status = self.catalog.videos[path].status;
                        let icon = match status {
                            Status::Ready(info) if info.duration.is_none() => Icon::Warning,
                            Status::Ready(_) => Icon::Ready,
                            Status::Pending => Icon::Pending,
                            Status::Error => Icon::Error,
                        };
                        (name, Some(icon))
                    })
                    .collect();
                let title = if directory.as_os_str().is_empty() {
                    "Библиотека".into()
                } else {
                    label(directory)
                };
                canvas.menu(&title, &rows, *selected, self.config.items_per_page);
                if rows.is_empty() {
                    canvas.text(2, 12, "Нет видео", true);
                }
            }
            Page::Details { path, .. } => {
                canvas.title(&label(path));
                match self.catalog.videos.get(path).map(|entry| entry.status) {
                    Some(Status::Ready(info)) => {
                        let status = if info.duration.is_some() {
                            "Готово"
                        } else {
                            "Нет длительности"
                        };
                        canvas.text(2, 12, status, true);
                        canvas.text(2, 23, &format!("{}X{}", info.width, info.height), true);
                        if let Some(secs) = info.duration {
                            canvas.text(2, 34, &format!("{:.0} сек", secs), true);
                        }
                    }
                    Some(Status::Pending) => canvas.text(2, 12, "Ожидание", true),
                    _ => canvas.text(2, 12, "Ошибка", true),
                }
                canvas.text(2, 45, &format!("FPS: {}", self.config.video_fps), true);
            }
        }
    }
}

fn ready_files(catalog: &Catalog, directory: Option<&Path>) -> Vec<PathBuf> {
    catalog
        .videos
        .iter()
        .filter(|(path, video)| {
            matches!(video.status, Status::Ready(_))
                && directory.is_none_or(|dir| path.parent() == Some(dir))
        })
        .map(|(path, _)| path.clone())
        .collect()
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
    fn refreshed_playlists_keep_the_current_clip_and_include_added_files() {
        for source in [
            Playlist::Directory(PathBuf::from("Films")),
            Playlist::Shuffle,
        ] {
            let current = PathBuf::from("Films/first.mp4");
            let added = PathBuf::from("Films/second.mp4");
            let mut playing = Playback::new(vec![current.clone()], source);
            playing.position = 15.0;

            playing.update_playlist(vec![current.clone(), added.clone()]);

            assert_eq!(playing.current_path(), current);
            assert_eq!(playing.position, 15.0);
            assert_eq!(playing.files, vec![current, added]);
        }
    }

    #[tokio::test]
    async fn seeking_keeps_the_preview_and_draws_an_accumulated_center_label() {
        let settings = pepeunit_client::Settings::default();
        let config = Config::read(&settings, Path::new(".")).unwrap();
        let geometry = config.geometry;
        let tools = Arc::new(MediaTools::load().unwrap());
        let mut app = App::new(config, Arc::new(Catalog::default()), tools);
        app.start(vec![PathBuf::from("film.mp4")], Playlist::Single);
        let playing = app.playing.as_mut().unwrap();
        playing.position = 20.0;
        playing.last_frame = Some(vec![u8::MAX; geometry.packed_len()]);
        playing.waiting_for_frame = false;

        app.action(Action::Right);
        app.action(Action::Right);

        let frame = app.frame().unwrap();
        let playing = app.playing.as_ref().unwrap();
        assert_eq!(playing.position, 30.0);
        assert_eq!(playing.overlay().as_deref(), Some("+10"));
        assert!(playing.decoder.is_none());
        assert_eq!(frame.pixels[0], u8::MAX);
        assert!(frame.pixels[4 * 128 + 52] != u8::MAX);
    }

    #[test]
    fn preserves_encoder_wire_and_wraparound() {
        assert!(matches!(Action::parse(b"Double"), Some(Action::Double)));
        assert!(Action::parse(b"Double\n").is_none());
        assert_eq!(turn(0, 3, Action::Right), 2);
        assert_eq!(turn(2, 3, Action::Left), 0);
    }
}
