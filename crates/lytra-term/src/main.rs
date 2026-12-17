// No console window behind the terminal in release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod blink;
mod blocks;
mod chrome;
mod complete;
mod editor;
mod highlight;
mod history;
mod input_box;
mod keymap;
mod layout;
mod menu;
mod panes;
mod tabs;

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
    let config = Config::load_or_default();

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .context("could not start the window event loop")?;
    // Sleep until something happens: no polling, 0% CPU when idle.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = App::new(config, event_loop.create_proxy());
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
