//! Native output discovery. The host is selected explicitly on each platform.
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

struct Output {
    id: DeviceId,
    name: String,
    device: cpal::Device,
}

fn explicit_output(id: &DeviceId) -> bool {
    // CPAL exposes synthetic PipeWire endpoints that follow the system default.
    // Only concrete nodes are suitable for a confirmed Main assignment.
    #[cfg(target_os = "linux")]
    if matches!(id.id(), "output_default" | "sink_default" | "input_default") {
        return false;
    }
    id.host() == BACKEND && !id.id().is_empty()
}

fn outputs() -> Result<Vec<Output>, String> {
    let host = cpal::host_from_id(BACKEND).map_err(|e| format!("Cannot open {BACKEND}: {e}"))?;
    let devices = host
        .output_devices()
        .map_err(|e| format!("Cannot list outputs: {e}"))?;
    let mut outputs = Vec::new();
    for device in devices {
        let id = device
            .id()
            .map_err(|e| format!("Output identification failed: {e}"))?;
        if explicit_output(&id) {
            let name = device
                .description()
                .map(|d| d.name().to_owned())
                .unwrap_or_else(|_| id.to_string());
            outputs.push(Output { id, name, device });
        }
    }
    if outputs.is_empty() {
        return Err(format!(
            "No named {BACKEND} outputs available. Main stays silent."
        ));
    }
    Ok(outputs)
}

pub fn list() -> Result<(), String> {
    let outputs = outputs()?;
    println!("{} outputs", BACKEND.name());
    for output in outputs {
        let config = match output.device.default_output_config() {
            Ok(c) => {
                let pairs = match usize::from(c.channels()) {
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
        println!("{} · {config}\n  {}", output.name, output.id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_endpoints_are_selectable() {
        assert!(!explicit_output(&DeviceId::new(BACKEND, "")));
        assert!(explicit_output(&DeviceId::new(BACKEND, "stereo-1")));
        #[cfg(target_os = "linux")]
        for id in ["output_default", "sink_default", "input_default"] {
            assert!(!explicit_output(&DeviceId::new(BACKEND, id)));
        }
    }
}
