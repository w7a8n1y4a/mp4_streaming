mod app;
mod config;
mod frame;
mod media;
mod publish;
mod runtime;
mod ui;

use app::{Action, App};
use config::Config;
use media::Catalog;
use pepeunit_client::PepeunitClient;
use runtime::MediaTools;
use std::{io, path::Path, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Interval, MissedTickBehavior, interval},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let executable = std::env::current_exe()?;
    let home = executable
        .parent()
        .ok_or_else(|| io::Error::other("Executable directory unavailable"))?
        .to_owned();
    let builder = PepeunitClient::builder(home.join(".env"), home.join("log.ndjson"));
    let client = runtime::build_client(builder)?;
    let initial = Config::read(&client.settings(), &home).map_err(|name| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Invalid setting {name}"),
        )
    })?;
    let tools = Arc::new(MediaTools::load()?);
    let (configured, mut configuration) = watch::channel(initial.clone());
    client.set_settings_update_handler(move |client, settings| {
        let configured = configured.clone();
        let result = Config::read(&settings, &home);
        async move {
            match result {
                Ok(config) => {
                    configured.send_if_modified(|current| {
                        if *current == config {
                            false
                        } else {
                            *current = config;
                            true
                        }
                    });
                }
                Err(name) => {
                    client
                        .logger()
                        .error(format!(
                            "Invalid video setting {name}; keeping the active configuration"
                        ))
                        .await?;
                }
            }
            Ok(())
        }
    });
    let (actions, mut control) = mpsc::channel(32);
    client.set_mqtt_input_handler(move |client, message| {
        let action = if client.io_topics().input_name(&message.topic) == Some("encoder_action") {
            Action::parse(&message.payload)
        } else {
            None
        };
        let actions = actions.clone();
        async move {
            if let Some(action) = action {
                let _ = actions.send(action).await;
            }
            Ok(())
        }
    })?;

    let (indexed, mut catalog) = watch::channel(Arc::new(Catalog::default()));
    let (rescan, rescan_state) = watch::channel(0_u64);
    let mut indexer = start_index(&initial.root, &tools, &indexed, &rescan_state);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    tokio::select! {
        _ = connect(&client) => {},
        result = &mut interrupt => { indexer.abort(); result?; return Ok(()) },
    }

    let (rendered, frames) = watch::channel(None);
    let (reconnect, network) = watch::channel(0_u64);
    let sender = tokio::spawn(publish::send_frames(client.clone(), frames, reconnect));
    let library = tokio::spawn(publish::send_library(
        client.clone(),
        indexed.subscribe(),
        network,
    ));
    let state_client = client.clone();
    let mut state_cycle = tokio::spawn(async move { state_client.run_main_cycle().await });
    let mut app = App::new(initial, catalog.borrow_and_update().clone(), tools.clone());
    let mut fps = app.fps();
    let mut clock = frame_clock(fps);
    let result = loop {
        let paint_now = tokio::select! {
            result = &mut interrupt => break result.map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) }),
            result = &mut state_cycle => break result.map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })
                .and_then(|result| result.map_err(|error| Box::new(error) as Box<dyn std::error::Error>)),
            Ok(()) = configuration.changed() => {
                let next = configuration.borrow_and_update().clone();
                if next.root != app.config.root {
                    indexer.abort();
                    let empty = Arc::new(Catalog::default());
                    indexed.send_replace(empty.clone());
                    app.replace_catalog(empty);
                    indexer = start_index(&next.root, &tools, &indexed, &rescan_state);
                }
                app.reconfigure(next);
                false
            },
            Ok(()) = catalog.changed() => {
                app.replace_catalog(catalog.borrow_and_update().clone());
                false
            },
            Some(action) = control.recv() => {
                if app.action(action) { rescan.send_modify(|revision| *revision = revision.wrapping_add(1)); }
                false
            },
            _ = clock.tick() => true,
        };
        if paint_now && let Some(frame) = app.frame() {
            rendered.send_replace(Some(Arc::new(frame)));
        }
        let next_fps = app.fps();
        if next_fps != fps {
            fps = next_fps;
            clock = frame_clock(fps);
        }
    };
    drop(app);
    indexer.abort();
    sender.abort();
    library.abort();
    if !state_cycle.is_finished() {
        client.stop_main_cycle();
        let _ = state_cycle.await;
    }
    let disconnect = client.disconnect().await;
    result?;
    disconnect?;
    Ok(())
}

fn frame_clock(fps: u32) -> Interval {
    let mut clock = interval(Duration::from_secs_f64(1.0 / f64::from(fps)));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    clock
}

fn start_index(
    root: &Path,
    tools: &Arc<MediaTools>,
    indexed: &watch::Sender<Arc<Catalog>>,
    rescan: &watch::Receiver<u64>,
) -> JoinHandle<()> {
    tokio::spawn(media::index(
        root.to_owned(),
        tools.clone(),
        rescan.clone(),
        indexed.clone(),
    ))
}

async fn connect(client: &PepeunitClient) {
    let mut wait = Duration::from_secs(2);
    loop {
        if client.connect().await.is_ok() {
            return;
        }
        let _ = client
            .logger()
            .warning("Startup connection unavailable; retrying")
            .await;
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}
