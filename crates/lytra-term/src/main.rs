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
mod docs;
mod editor;
mod file_search;
mod files;
mod find_files;
mod handoff;
mod highlight;
mod history;
mod icons;
mod ime;
mod input_box;
mod keymap;
mod launch;
mod layout;
mod markdown;
mod menu;
mod panes;
mod search;
mod settings;
mod settings_page;
mod sidebar;
mod tabs;
mod text_field;
mod tooltip;
mod zoom;

use anyhow::Context;
use lytra_term_config::Config;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::app::{App, AppEvent};
use crate::launch::Launch;

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,lytra_term=info"),
    )
    .init();

    let launch = Launch::parse(std::env::args_os().skip(1));
    if launch.in_tab && handoff::send(launch.folder.as_deref()) {
        return Ok(());
    }
    // Shells start in the home folder unless told otherwise, not wherever the
    // shortcut or the installer ran us. Also, Windows does not let anyone
    // delete or rename a folder a program is in, and Explorer starts us
    // inside the one clicked: only the shell should be there.
    if let Some(home) = dirs::home_dir()
        && let Err(err) = std::env::set_current_dir(&home)
    {
        log::warn!("could not move to {}: {err}", home.display());
    }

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
    let tabs = proxy.clone();
    handoff::listen(move |folder| {
        // Fails only while shutting down.
        let _ = tabs.send_event(AppEvent::OpenTab(folder));
    });
    let config_error = config_error.map(|err| err.summary());
    let mut app = App::new(config, config_error, proxy, launch.folder);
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
