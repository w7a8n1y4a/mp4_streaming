use crate::frame::Geometry;
use pepeunit_client::Settings;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub root: PathBuf,
    pub video_fps: u32,
    pub ui_fps: u32,
    pub geometry: Geometry,
    pub items_per_page: usize,
    pub seek_seconds: u32,
}

impl Config {
    pub fn read(settings: &Settings, home: &Path) -> Result<Self, &'static str> {
        let num = |name, default, min, max| match settings.get(name) {
            None => Ok(default),
            Some(value) => value
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| (min..=max).contains(value))
                .ok_or(name),
        };
        let root = match settings.get("VIDEO_DIR") {
            None => home.join("Videos"),
            Some(value) => home.join(
                value
                    .as_str()
                    .filter(|path| !path.is_empty() && path.len() <= 4096 && !path.contains('\0'))
                    .ok_or("VIDEO_DIR")?,
            ),
        };
        Ok(Self {
            root,
            video_fps: num("VIDEO_FPS", 20, 1, 30)?,
            ui_fps: num("UI_FPS", 5, 1, 30)?,
            geometry: Geometry {
                width: num("WIDTH", 128, 32, 256)? as u16,
                height: num("HEIGHT", 64, 24, 128)? as u16,
            },
            items_per_page: num("ITEMS_PER_PAGE", 4, 1, 12)? as usize,
            seek_seconds: num("SEEK_SECONDS", 5, 1, 600)?,
        })
    }
}
