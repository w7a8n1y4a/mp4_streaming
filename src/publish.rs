use crate::{
    frame::{Frame, FrameEncoder},
    media::{Catalog, Status},
};
use pepeunit_client::PepeunitClient;
use serde::Serialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const FRAME_TOPIC: &str = "frame_stream";
const LIBRARY_TOPIC: &str = "library_list";
const SEND_RETRY: Duration = Duration::from_millis(250);

pub async fn send_frames(
    client: PepeunitClient,
    mut frames: watch::Receiver<Option<Arc<Frame>>>,
    reconnect: watch::Sender<u64>,
) {
    let mut encoder = FrameEncoder::new();
    let mut topics = client.io_topics();
    let mut connected = false;
    if frames.wait_for(Option::is_some).await.is_err() {
        return;
    }
    loop {
        let current = client.io_topics();
        if !Arc::ptr_eq(&current, &topics) {
            topics = current;
            encoder.reconnect();
            connected = false;
        }
        let frame = frames.borrow_and_update().clone().expect("frame available");
        let now = Instant::now();
        if let Some(packet) = encoder.prepare(&frame, now) {
            match client.publish_to_topics(FRAME_TOPIC, packet).await {
                Ok(true) => {
                    encoder.commit(&frame, Instant::now());
                    if !connected {
                        reconnect.send_modify(|revision| *revision = revision.wrapping_add(1));
                        connected = true;
                    }
                }
                Ok(false) | Err(_) => {
                    if connected {
                        encoder.reconnect();
                    }
                    connected = false;
                    tokio::time::sleep(SEND_RETRY).await;
                    continue;
                }
            }
        }
        let refresh_at = encoder.refresh_at();
        tokio::select! {
            biased;
            result = frames.changed() => if result.is_err() { return },
            () = tokio::time::sleep_until(refresh_at.unwrap_or(now).into()), if refresh_at.is_some() => {},
        }
    }
}

#[derive(Serialize)]
struct LibraryEntry<'a> {
    path: &'a str,
    status: &'static str,
}

#[derive(Serialize)]
struct LibraryList<'a> {
    total: usize,
    truncated: bool,
    files: Vec<LibraryEntry<'a>>,
}

fn library_payload(catalog: &Catalog) -> Vec<u8> {
    let files: Vec<_> = catalog
        .videos
        .iter()
        .filter_map(|(path, video)| {
            let path = path
                .to_str()
                .filter(|path| path.len() <= 192 && !path.chars().any(char::is_control))?;
            let status = match video.status {
                Status::Pending => "Pending",
                Status::Ready(_) => "Ready",
                Status::Error => "Error",
            };
            Some(LibraryEntry { path, status })
        })
        .take(128)
        .collect();
    serde_json::to_vec(&LibraryList {
        total: catalog.videos.len(),
        truncated: catalog.videos.len() != files.len(),
        files,
    })
    .expect("ordinary catalog strings serialize")
}

pub async fn send_library(
    client: PepeunitClient,
    mut catalog: watch::Receiver<Arc<Catalog>>,
    mut network: watch::Receiver<u64>,
) {
    let mut topics = client.io_topics();
    let mut previous = Arc::new(Catalog::default());
    let mut payload = library_payload(&previous);
    let mut last = None;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            result = catalog.changed() => if result.is_err() { return; },
            result = network.changed() => if result.is_ok() { last = None; } else { return; },
            _ = tick.tick() => {},
        }
        let current = client.io_topics();
        if !Arc::ptr_eq(&current, &topics) {
            topics = current;
            last = None;
        }
        let snapshot = catalog.borrow_and_update().clone();
        if !Arc::ptr_eq(&snapshot, &previous) {
            payload = library_payload(&snapshot);
            previous = snapshot;
        }
        if last.as_ref() != Some(&payload)
            && client
                .publish_to_topics(LIBRARY_TOPIC, payload.clone())
                .await
                .is_ok_and(|sent| sent)
        {
            last = Some(payload.clone());
        }
    }
}
