//! A finite processing check on the plugin's default sound. No audio device,
//! project data, editor windows or real-time thread are involved.
use rindra_protocol::{FRAMES, RATE, Report, Stimulus, valid_id};
use std::path::Path;
use vst3_host::{AudioBusConfig, BusDirection, MidiChannel, MidiController, MidiEvent, Vst3Host};

const CHANNEL: MidiChannel = MidiChannel::Ch1;
const PEDAL: MidiController = MidiController::Midi1(64);

pub(crate) fn channel_count(buses: &[AudioBusConfig]) -> Result<u32, &'static str> {
    if buses.len() > 64 || buses.iter().any(|b| b.channel_count > 64) {
        return Err("Audio bus layout exceeds probe limits.");
    }
    Ok(buses
        .iter()
        .filter(|b| b.active)
        .map(|b| b.channel_count as u32)
        .sum())
}

pub fn render(path: &Path, id: &str) -> Result<Report, Box<dyn std::error::Error>> {
    if !valid_id(id) {
        return Err("Invalid VST3 class ID.".into());
    }
    let mut host = Vst3Host::builder()
        .sample_rate(f64::from(RATE))
        .block_size(FRAMES)
        .build()?;
    let mut plugin = host.load_plugin_class(path, id)?;
    let info = plugin.info();
    if !info.uid.eq_ignore_ascii_case(id) {
        return Err("The loaded class differs from the selected ID.".into());
    }
    let midi = info.has_midi_input;
    let instrument = info
        .category
        .split('|')
        .any(|tag| tag.eq_ignore_ascii_case("Instrument"));
    let layout = plugin.audio_bus_layout()?;
    let input_channels = channel_count(&layout.inputs)?;
    let output_channels = channel_count(&layout.outputs)?;
    if output_channels == 0 {
        return Err("No active audio outputs.".into());
    }
    let stimulus = if midi && (instrument || input_channels == 0) {
        Stimulus::Note
    } else if input_channels > 0 {
        Stimulus::Impulse
    } else {
        return Err("No MIDI or active audio inputs to test.".into());
    };
    let pedal_mapping = midi
        && plugin
            .midi_controller_assignments(BusDirection::Input)?
            .iter()
            .any(|a| a.bus == 0 && a.channel == CHANNEL && a.controller == PEDAL);
    let mut buffers = plugin.create_bus_audio_buffers(FRAMES)?;
    plugin.start_processing()?;
    let mut report = Report {
        id: id.to_owned(),
        input_channels,
        output_channels,
        midi,
        pedal_mapping,
        editor: plugin.has_editor(),
        latency_samples: plugin.latency_samples(),
        stimulus,
        peak: 0.0,
        first_signal: None,
    };

    for block in 0..RATE as usize / FRAMES {
        buffers.clear();
        match report.stimulus {
            Stimulus::Note => match block {
                0 => plugin.send_midi_event_at(
                    MidiEvent::NoteOn {
                        channel: CHANNEL,
                        note: 60,
                        velocity: 96,
                    },
                    32,
                )?,
                75 | 225 if pedal_mapping => plugin.send_midi_controller_at(
                    0,
                    CHANNEL,
                    PEDAL,
                    if block == 75 { 1.0 } else { 0.0 },
                    0,
                )?,
                150 => plugin.send_midi_event_at(
                    MidiEvent::NoteOff {
                        channel: CHANNEL,
                        note: 60,
                        velocity: 0,
                    },
                    32,
                )?,
                _ => (),
            },
            Stimulus::Impulse if block == 0 => {
                for bus in buffers.inputs.iter_mut().filter(|b| b.active) {
                    for channel in &mut bus.channels {
                        channel[32] = 0.1;
                    }
                }
            }
            Stimulus::Impulse => (),
        }
        plugin.process_bus_audio(&mut buffers)?;
        for bus in buffers.outputs.iter().filter(|b| b.active) {
            for channel in &bus.channels {
                measure(&mut report, block, channel)?;
            }
        }
    }
    plugin.stop_processing()?;
    Ok(report)
}

fn measure(report: &mut Report, block: usize, samples: &[f32]) -> Result<(), String> {
    for (i, &value) in samples.iter().enumerate() {
        if !value.is_finite() {
            return Err(format!(
                "Non-finite plugin output at sample {}. Processing stopped.",
                block * FRAMES + i
            ));
        }
        let level = value.abs();
        report.peak = report.peak.max(level);
        if level > 1e-6 {
            let sample = (block * FRAMES + i) as u32;
            report.first_signal = Some(report.first_signal.map_or(sample, |old| old.min(sample)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            id: "0".repeat(32),
            input_channels: 0,
            output_channels: 2,
            midi: true,
            pedal_mapping: false,
            editor: false,
            latency_samples: 0,
            stimulus: Stimulus::Note,
            peak: 0.0,
            first_signal: None,
        }
    }

    #[test]
    fn measures_first_signal_across_channels_and_absolute_peak_across_blocks() {
        let mut r = report();
        measure(&mut r, 0, &[0.0, 1e-7]).unwrap();
        assert_eq!(r.first_signal, None);
        measure(&mut r, 1, &[0.0, 0.0, -0.52]).unwrap();
        measure(&mut r, 1, &[0.0, 0.05]).unwrap();
        measure(&mut r, 2, &[-0.8]).unwrap();
        assert_eq!(r.first_signal, Some(129));
        assert_eq!(r.peak, 0.8);
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(measure(&mut r, 3, &[value]).is_err());
        }
    }

    #[test]
    fn validates_bus_limits_before_allocating_buffers() {
        let bus = AudioBusConfig {
            channel_count: 2,
            active: true,
        };
        assert_eq!(
            channel_count(&[
                bus,
                AudioBusConfig {
                    active: false,
                    ..bus
                }
            ]),
            Ok(2)
        );
        assert!(channel_count(&[bus; 65]).is_err());
        assert!(
            channel_count(&[AudioBusConfig {
                channel_count: usize::MAX,
                ..bus
            }])
            .is_err()
        );
    }
}
