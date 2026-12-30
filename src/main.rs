//! `IceHub`: a desktop manager for `OpenSteamTool`, Steamless, and the KRKRZ patch.
//!
//! `ui` renders state and queues [`job::Job`]s; `job` runs them one at a time; every
//! other module is plain functions over [`env::Env`]. See `ARCHITECTURE.md`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod deploy;
mod env;
mod files;
mod job;
mod krkrz;
mod load;
mod lua;
mod net;
mod sources;
mod steam;
mod tools;
mod ui;
mod unpack;

use std::{fs, fs::File, panic};

use anyhow::{Context, Result, anyhow};
use eframe::{NativeOptions, egui::ViewportBuilder, icon_data::from_png_bytes};

fn main() {
    if let Err(error) = run() {
        rfd::MessageDialog::new().set_title("IceHub").set_description(format!("{error:#}")).show();
    }
}

fn run() -> Result<()> {
    let data = env::data_dir()?;
    fs::create_dir_all(&data)?;
    // Held until the process exits. Being alone is what lets everything else skip locking.
    let instance = File::create(data.join("icehub-instance.lock")).context("另一個 IceHub 已在執行")?;
    instance.try_lock().context("另一個 IceHub 已在執行")?;

    let panic_log = data.join("logs").join("panic.log");
    panic::set_hook(Box::new(move |panic| drop(files::write(&panic_log, panic.to_string().as_bytes()))));

    let viewport = ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([760.0, 480.0])
        .with_icon(from_png_bytes(include_bytes!("../assets/icon.png"))?);
    let options = NativeOptions { viewport, ..NativeOptions::default() };
    let title = concat!("IceHub v", env!("CARGO_PKG_VERSION"));
    eframe::run_native(title, options, Box::new(|context| Ok(Box::new(ui::App::new(&context.egui_ctx, data)))))
        .map_err(|error| anyhow!("無法開啟視窗：{error}"))
}
