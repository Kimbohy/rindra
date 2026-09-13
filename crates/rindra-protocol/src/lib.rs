//! Control messages only. Audio samples never travel as JSON.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};

const HEADER: [u8; 4] = *b"RIN\x02";
const MAX_BYTES: usize = 256 * 1024;

/// Session bytes follow the JSON header in a separate length-prefixed frame.
/// A preset path is supplied by the musician, never by a saved rack.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Patch {
    Default,
    Preset(std::path::PathBuf),
    Restore,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Capture {
    Saved,
    Restored,
    Unavailable(String),
}

pub const MAX_STATE: usize = 16 * 1024 * 1024;

fn state_length(n: usize) -> io::Result<usize> {
    if (1..=MAX_STATE).contains(&n) {
        Ok(n)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid plugin state size",
        ))
    }
}

pub fn send_state(mut writer: impl Write, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(&(state_length(bytes.len())? as u32).to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}

pub fn receive_state(mut reader: impl Read) -> io::Result<Vec<u8>> {
    let mut size = [0; 4];
    reader.read_exact(&mut size)?;
    let mut bytes = vec![0; state_length(u32::from_le_bytes(size) as usize)?];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Scan,
    Probe {
        id: String,
    },
    Live {
        id: String,
        address: String,
        rate: u32,
        frames: u32,
        instrument: u32,
        patch: Patch,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Class {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub categories: Vec<String>,
}

pub const RATE: u32 = 48_000;
pub const FRAMES: usize = 128;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Stimulus {
    Note,
    Impulse,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub input_channels: u32,
    pub output_channels: u32,
    pub midi: bool,
    pub pedal_mapping: bool,
    pub editor: bool,
    pub latency_samples: u32,
    pub stimulus: Stimulus,
    pub peak: f32,
    pub first_signal: Option<u32>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Classes(Vec<Class>),
    Rendered(Report),
    Ready {
        id: String,
        latency_samples: u32,
        channels: u32,
        pedal: bool,
        capture: Capture,
    },
    Failed(String),
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn length(len: usize) -> io::Result<usize> {
    if (1..=MAX_BYTES).contains(&len) {
        Ok(len)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker frame length",
        ))
    }
}

pub fn send(mut writer: impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(message)?;
    let size = length(bytes.len())? as u32;
    writer.write_all(&HEADER)?;
    writer.write_all(&size.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

pub fn receive<T: DeserializeOwned>(mut reader: impl Read) -> io::Result<T> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    if header != HEADER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incompatible worker protocol",
        ));
    }
    let mut size = [0; 4];
    reader.read_exact(&mut size)?;
    let mut bytes = vec![0; length(u32::from_le_bytes(size) as usize)?];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_frames_preserve_metadata() {
        let mut bytes = Vec::new();
        let reply = Reply::Classes(vec![Class {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "Pianô".into(),
            vendor: "Rindra".into(),
            version: "1".into(),
            categories: vec!["Instrument".into(), "Synth".into()],
        }]);
        send(&mut bytes, &Request::Scan).unwrap();
        send(&mut bytes, &reply).unwrap();
        let mut source = &bytes[..];
        assert_eq!(receive::<Request>(&mut source).unwrap(), Request::Scan);
        assert_eq!(receive::<Reply>(&mut source).unwrap(), reply);
        assert!(source.is_empty());
    }

    #[test]
    fn rejects_bad_versions_invalid_json_short_and_oversized_frames() {
        for input in [
            b"RIN\x01".as_slice(),
            b"RIN\x02\0\0\0\0",
            b"RIN\x02\xff\xff\xff\xff",
            b"RIN\x02\x01\0\0\0?",
            b"RIN\x02\x04\0\0\0ab",
        ] {
            assert!(receive::<Request>(input).is_err());
        }
        let mut output = Vec::new();
        assert!(send(&mut output, &Reply::Failed("x".repeat(MAX_BYTES))).is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn binary_state_has_independent_limits_and_must_be_complete() {
        let data = vec![255; MAX_BYTES + 1];
        let mut bytes = Vec::new();
        send_state(&mut bytes, &data).unwrap();
        assert_eq!(receive_state(&bytes[..]).unwrap(), data);
        assert!(receive_state(&bytes[..bytes.len() - 1]).is_err());
        assert!(receive_state(&u32::MAX.to_le_bytes()[..]).is_err());
        assert!(send_state(&mut bytes, &[]).is_err());
    }

    #[test]
    fn validates_exact_class_ids() {
        assert!(valid_id("0123456789abcdef0123456789ABCDEF"));
        assert!(!valid_id("not-a-class"));
        assert!(!valid_id(&"Z".repeat(32)));
    }
}
