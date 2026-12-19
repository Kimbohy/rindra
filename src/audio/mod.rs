//! Native audio discovery. The host is selected explicitly on each platform.
mod check;
#[cfg(feature = "midi")]
mod play;
mod stream;
pub use check::check;
#[cfg(feature = "midi")]
pub use play::play;

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{DeviceId, HostId};

#[cfg(target_os = "linux")]
const BACKEND: HostId = HostId::PipeWire;
#[cfg(target_os = "windows")]
const BACKEND: HostId = HostId::Wasapi;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("Native audio currently targets Linux and Windows.");

struct Endpoint {
    id: DeviceId,
    name: String,
    device: cpal::Device,
}

fn explicit_device(id: &DeviceId) -> bool {
    // CPAL exposes synthetic PipeWire endpoints that follow the system default.
    // Only concrete nodes are suitable for a confirmed input or output.
    #[cfg(target_os = "linux")]
    if matches!(id.id(), "output_default" | "sink_default" | "input_default") {
        return false;
    }
    id.host() == BACKEND && !id.id().is_empty()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Playback,
    Capture,
}

impl Direction {
    fn label(self) -> &'static str {
        match self {
            Self::Playback => "outputs",
            Self::Capture => "audio inputs",
        }
    }

    fn accepts(self, input: bool, output: bool) -> bool {
        match self {
            Self::Playback => output,
            // PipeWire also advertises sink loopback as duplex. A console
            // return must never select the playback device's own monitor.
            Self::Capture => input && !output,
        }
    }
}

fn devices(direction: Direction) -> Result<Vec<Endpoint>, String> {
    let host = cpal::host_from_id(BACKEND).map_err(|e| format!("Cannot open {BACKEND}: {e}"))?;
    let devices = host
        .devices()
        .map_err(|e| format!("Cannot list devices: {e}"))?;
    let mut endpoints = Vec::new();
    for device in devices {
        if !direction.accepts(device.supports_input(), device.supports_output()) {
            continue;
        }
        let id = device
            .id()
            .map_err(|e| format!("Device identification failed: {e}"))?;
        if explicit_device(&id) {
            let name = device
                .description()
                .map(|d| d.name().to_owned())
                .unwrap_or_else(|_| id.to_string());
            endpoints.push(Endpoint { id, name, device });
        }
    }
    if endpoints.is_empty() {
        return Err(format!(
            "No named {BACKEND} {} available.",
            direction.label()
        ));
    }
    Ok(endpoints)
}

pub fn list(direction: Direction) -> Result<(), String> {
    let devices = devices(direction)?;
    println!("{} {}", BACKEND.name(), direction.label());
    for endpoint in devices {
        let format = match direction {
            Direction::Playback => endpoint.device.default_output_config(),
            Direction::Capture => endpoint.device.default_input_config(),
        };
        let config = match format {
            Ok(c) => {
                let pairs = match usize::from(c.channels()) {
                    1 if direction == Direction::Capture => "mono".to_owned(),
                    2 | 3 => "pair 1".to_owned(),
                    n if (4..=stream::MAX_PAIRS * 2).contains(&n) => format!("pairs 1–{}", n / 2),
                    _ => "unsupported channel count".to_owned(),
                };
                format!(
                    "{} channels · {pairs} · {} Hz · {}",
                    c.channels(),
                    c.sample_rate(),
                    c.sample_format()
                )
            }
            Err(e) => format!("Cannot query format: {e}"),
        };
        println!("{} · {config}\n  {}", endpoint.name, endpoint.id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_excludes_outputs_and_sink_loopback() {
        assert!(Direction::Capture.accepts(true, false));
        assert!(!Direction::Capture.accepts(true, true));
        assert!(!Direction::Capture.accepts(false, true));
        assert!(!Direction::Capture.accepts(false, false));
        assert!(Direction::Playback.accepts(true, true));
        assert!(Direction::Playback.accepts(false, true));
        assert!(!Direction::Playback.accepts(true, false));
    }

    #[test]
    fn only_explicit_endpoints_are_selectable() {
        assert!(!explicit_device(&DeviceId::new(BACKEND, "")));
        assert!(explicit_device(&DeviceId::new(BACKEND, "stereo-1")));
        #[cfg(target_os = "linux")]
        for id in ["output_default", "sink_default", "input_default"] {
            assert!(!explicit_device(&DeviceId::new(BACKEND, id)));
        }
    }
}
