//! One native bundle per process. Read the versioned request before loading
//! any code from the bundle. The main application owns the deadline.
#![forbid(unsafe_code)]

mod live;
mod plugin;
mod probe;

use rindra_protocol::{self as wire, Class, Reply, Request};
use std::io;
use std::path::{Path, PathBuf};

fn classes(path: &Path) -> Result<Vec<Class>, String> {
    let factory = vst3_host::discovery::list_plugin_classes(path).map_err(|e| e.to_string())?;
    let mut classes = Vec::new();
    for info in factory.classes {
        if info.category != "Audio Module Class" {
            continue;
        }
        let vendor = if info.vendor.is_empty() {
            factory.factory.vendor.clone()
        } else {
            info.vendor
        };
        classes.push(Class {
            id: info.class_id,
            name: info.name,
            vendor,
            version: info.version,
            categories: info.sub_categories,
        });
    }
    if classes.is_empty() {
        return Err("No VST3 audio classes in this bundle.".into());
    }
    Ok(classes)
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && args.next().is_none())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Use rindra scan."))?;
    let request: Request = wire::receive(io::stdin().lock())?;
    let result = match request {
        Request::Live {
            id,
            address,
            rate,
            frames,
            instrument,
            patch,
        } => {
            return live::run(&path, &id, &address, rate, frames, instrument, patch);
        }
        Request::Scan => classes(&path).map(Reply::Classes),
        Request::Probe { id } => probe::render(&path, &id)
            .map(Reply::Rendered)
            .map_err(|e| e.to_string()),
    };
    wire::send(io::stdout().lock(), &result.unwrap_or_else(Reply::Failed))
}
