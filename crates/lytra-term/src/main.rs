// No console window behind the terminal in release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod attention;
mod blink;
mod blocks;
mod buffer;
mod chrome;
mod complete;
mod dialog;
mod editor;
mod file_search;
mod files;
mod find_files;
mod highlight;
mod history;
mod icons;
mod input_box;
mod keymap;
mod layout;
mod markdown;
mod menu;
mod panes;
mod search;
mod settings;
mod sidebar;
mod tabs;
mod tooltip;
mod zoom;

use anyhow::Context;
use lytra_term_config::Config;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::app::{App, AppEvent};

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,lytra_term=info"),
    )
    .init();

    move_old_files();
    let (config, config_error) = Config::load();
    let config_path = Config::default_path();
    if let Some(path) = &config_path
        && let Err(err) = Config::create_themes_dir(path)
    {
        log::warn!("could not write the themes folder: {err}");
    }

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .context("could not start the window event loop")?;
    // Sleep until something happens: no polling, 0% CPU when idle.
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    // Saved settings and themes apply without restarting.
    if let Some(path) = config_path {
        let proxy = proxy.clone();
        lytra_term_config::watch(path, move || {
            // Fails only when the event loop is gone, i.e. while shutting down.
            let _ = proxy.send_event(AppEvent::ConfigChanged);
        });
    }
    let mut app = App::new(config, config_error.map(|err| err.summary()), proxy);
    event_loop.run_app(&mut app).context("event loop failed")?;
    app.into_result()
}

/// The app was called "brisa" before: moves its folders (config and
/// history) to the new name, once, so nothing is lost.
fn move_old_files() {
    let bases = [dirs::config_dir(), dirs::data_dir()];
    for base in bases.into_iter().flatten() {
        let (old, new) = (base.join("brisa"), base.join("lytra-term"));
        if old.is_dir() && !new.exists() {
            match std::fs::rename(&old, &new) {
                Ok(()) => log::info!("moved {} to {}", old.display(), new.display()),
                Err(err) => log::warn!("could not move {}: {err}", old.display()),
            }
        }
    }
}
