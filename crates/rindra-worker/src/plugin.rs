//! Shared VST3 setup for the offline probe and live instruments.
use std::path::Path;
use vst3_host::{Plugin, Vst3Host};

const NEKOBI: &str = "2046504473616C636B654E4400000000";

fn needs_rate_setup(rate: u32, id: &str, version: &str) -> bool {
    cfg!(target_os = "linux")
        && rate != 44_100
        && id.eq_ignore_ascii_case(NEKOBI)
        && version == "1.1.0"
}

pub fn load(
    path: &Path,
    id: &str,
    rate: u32,
    frames: usize,
) -> Result<Plugin, Box<dyn std::error::Error>> {
    if !rindra_protocol::valid_id(id) {
        return Err("Invalid VST3 class ID.".into());
    }
    let mut host = Vst3Host::builder()
        .sample_rate(f64::from(rate))
        .block_size(frames)
        .build()?;
    let mut open = || -> Result<Plugin, Box<dyn std::error::Error>> {
        let plugin = host.load_plugin_class(path, id)?;
        if !plugin.info().uid.eq_ignore_ascii_case(id) {
            return Err("The loaded class differs from the selected ID.".into());
        }
        Ok(plugin)
    };
    let mut plugin = open()?;
    if needs_rate_setup(rate, id, &plugin.info().version) {
        // Nekobi 1.1.0 fixes its oscillator period at construction. DPF
        // remembers setupProcessing's rate for the next instance. Keep the
        // first instance alive until the second exists. ModuleExit clears
        // DPF's defaults, so repeat this setup on every load, including Panic.
        plugin.reconfigure(f64::from(rate), frames)?;
        return open();
    }
    Ok(plugin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_setup_is_limited_to_affected_nekobi_instances() {
        assert_eq!(
            needs_rate_setup(48_000, &NEKOBI.to_lowercase(), "1.1.0"),
            cfg!(target_os = "linux")
        );
        assert!(!needs_rate_setup(44_100, NEKOBI, "1.1.0"));
        assert!(!needs_rate_setup(48_000, NEKOBI, "1.1.1"));
        assert!(!needs_rate_setup(48_000, &"0".repeat(32), "1.1.0"));
    }
}
