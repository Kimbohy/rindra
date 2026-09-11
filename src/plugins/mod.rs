//! The application walks directories. Only the sibling worker opens modules.
#[cfg(all(feature = "audio", feature = "midi"))]
pub mod live;
mod worker;

use rindra_protocol::{self as wire, Class, Reply, Request};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

fn defaults() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = env::var_os("HOME") {
            paths.push(PathBuf::from(home).join(".vst3"));
        }
        paths.extend([
            PathBuf::from("/usr/local/lib/vst3"),
            PathBuf::from("/usr/lib/vst3"),
        ]);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(common) = env::var_os("CommonProgramFiles") {
            paths.push(PathBuf::from(common).join("VST3"));
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join("Programs/Common/VST3"));
        }
    }
    paths
}

fn bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
}

#[derive(Default)]
struct Candidates {
    paths: BTreeSet<PathBuf>,
    errors: Vec<String>,
}

fn discover(roots: Vec<PathBuf>) -> Candidates {
    let mut found = Candidates::default();
    let mut pending = roots;
    let mut visited = BTreeSet::new();
    while let Some(path) = pending.pop() {
        let canonical = match path.canonicalize() {
            Ok(p) => p,
            Err(e) => {
                found.errors.push(format!("{} · {e}", path.display()));
                continue;
            }
        };
        if bundle(&path) {
            // Stop at bundle boundaries, including symlinks to bridged plugins.
            if canonical.is_dir() || canonical.is_file() {
                found.paths.insert(canonical);
            } else {
                found
                    .errors
                    .push(format!("Unsupported entry {}", path.display()));
            }
            continue;
        }
        if !canonical.is_dir() {
            found.errors.push(format!(
                "Expected a VST3 bundle or directory: {}",
                path.display()
            ));
            continue;
        }
        if !visited.insert(canonical) {
            continue;
        }
        match fs::read_dir(&path) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => {
                            let p = entry.path();
                            // Only follow explicit roots and VST3 symlinks.
                            if bundle(&p) || entry.file_type().is_ok_and(|t| t.is_dir()) {
                                pending.push(p);
                            }
                        }
                        Err(e) => found.errors.push(format!("{} · {e}", path.display())),
                    }
                }
            }
            Err(e) => found.errors.push(format!("{} · {e}", path.display())),
        }
    }
    found
}

fn inspect(path: &Path) -> Result<Vec<Class>, String> {
    match worker::request(path, Request::Scan, Duration::from_secs(10))? {
        Reply::Classes(classes)
            if !classes.is_empty() && classes.iter().all(|c| wire::valid_id(&c.id)) =>
        {
            Ok(classes)
        }
        _ => Err("Expected a list of VST3 audio classes with valid IDs.".into()),
    }
}

// Third-party metadata and errors may contain terminal control characters.
fn text(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

pub fn scan(args: &[String]) -> Result<(), String> {
    let roots = if args.is_empty() {
        defaults().into_iter().filter(|p| p.exists()).collect()
    } else {
        args.iter().map(PathBuf::from).collect()
    };
    let mut found = discover(roots);
    let mut count = 0;
    for path in &found.paths {
        let name = text(&path.to_string_lossy());
        match inspect(path) {
            Ok(classes) => {
                println!("{name}");
                for class in classes {
                    let tags = if class.categories.is_empty() {
                        "Unclassified".into()
                    } else {
                        text(&class.categories.join(" · "))
                    };
                    println!(
                        "  {} · {} {} · {tags}\n  {}",
                        text(&class.name),
                        text(&class.vendor),
                        text(&class.version),
                        class.id
                    );
                    count += 1;
                }
            }
            Err(error) => found.errors.push(format!("{name} · {error}")),
        }
    }
    for error in &found.errors {
        eprintln!("Skipped · {}", text(error));
    }
    println!(
        "Found {count} VST3 audio classes · {} bundles checked · {} errors",
        found.paths.len(),
        found.errors.len()
    );
    if !found.errors.is_empty() {
        return Err("Scan finished with errors. Check the skipped entries above.".into());
    }
    Ok(())
}

fn choose<'a>(classes: &'a [Class], requested: Option<&str>) -> Result<&'a Class, String> {
    let Some(id) = requested else {
        return match classes {
            [only] => Ok(only),
            _ => Err("Choose an explicit class ID from rindra scan for this bundle.".into()),
        };
    };
    if !wire::valid_id(id) {
        return Err("Expected a 32-digit hexadecimal class ID from rindra scan.".into());
    }
    let mut matches = classes.iter().filter(|c| c.id.eq_ignore_ascii_case(id));
    let Some(class) = matches.next() else {
        return Err("The selected class no longer exists in this bundle.".into());
    };
    if matches.next().is_some() {
        return Err("The selected class ID is ambiguous.".into());
    }
    Ok(class)
}

pub fn probe(args: &[String]) -> Result<(), String> {
    let (path, requested) = match args {
        [file] => (Path::new(file), None),
        [file, id] => (Path::new(file), Some(id.as_str())),
        _ => return Err("Use rindra probe BUNDLE.vst3 [CLASS_ID].".into()),
    };
    if !bundle(path) {
        return Err("Select one .vst3 bundle from rindra scan.".into());
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let classes = inspect(&path).map_err(|e| text(&e))?;
    let class = choose(&classes, requested)?;
    println!(
        "{} · {} {}\n  {}",
        text(&class.name),
        text(&class.vendor),
        text(&class.version),
        class.id
    );
    let request = Request::Probe {
        id: class.id.clone(),
    };
    let Reply::Rendered(report) =
        worker::request(&path, request, Duration::from_secs(30)).map_err(|e| text(&e))?
    else {
        return Err("Expected a processing report.".into());
    };
    if report.id != class.id
        || report.output_channels == 0
        || report.peak < 0.0
        || report.first_signal.is_some_and(|i| i >= wire::RATE)
    {
        return Err("Worker reported an inconsistent plugin or measurement.".into());
    }
    let yes = |flag| if flag { "yes" } else { "no" };
    println!(
        "Active channels · {} in · {} out · MIDI input {} · CC64 mapped on Ch 1 {} · editor advertised {}",
        report.input_channels,
        report.output_channels,
        yes(report.midi),
        yes(report.pedal_mapping),
        yes(report.editor)
    );
    let stimulus = match report.stimulus {
        wire::Stimulus::Note => "C4 velocity 96",
        wire::Stimulus::Impulse => "Audio impulse",
    };
    println!(
        "Offline · {} Hz · {} frames per block · {stimulus} at sample 32",
        wire::RATE,
        wire::FRAMES
    );
    println!(
        "Reported plugin latency · {} samples · peak {:.6}",
        report.latency_samples, report.peak
    );
    match report.first_signal {
        Some(n) => println!("First signal above −120 dBFS · sample {n}"),
        None => {
            return Err(
                "No signal detected. Check the default sound, routing and activation.".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_nested_folders_once_and_stops_at_bundle_boundaries() {
        let dir = env::temp_dir().join(format!("rindra-scan-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let a = dir.join("sub").join("A.vst3");
        let b = dir.join("B.VST3");
        fs::create_dir_all(a.join("contents.vst3")).unwrap();
        fs::write(&b, []).unwrap();
        fs::write(dir.join("ignore.so"), []).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("sub/loop")).unwrap();
        let found = discover(vec![dir.clone(), a.clone(), dir.join("missing.vst3")]);
        assert_eq!(
            found.paths,
            BTreeSet::from([a.canonicalize().unwrap(), b.canonicalize().unwrap()])
        );
        assert_eq!(found.errors.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn multi_class_bundles_require_an_exact_unique_selection() {
        let a = Class {
            id: "A".repeat(32),
            name: "Synth".into(),
            vendor: "Vendor".into(),
            version: "1".into(),
            categories: vec![],
        };
        let mut b = a.clone();
        b.id = "B".repeat(32);
        let both = [a, b];
        assert_eq!(choose(&both[..1], None).unwrap(), &both[0]);
        assert!(choose(&both, None).is_err());
        assert_eq!(choose(&both, Some(&"b".repeat(32))).unwrap(), &both[1]);
        assert!(choose(&both, Some(&"c".repeat(32))).is_err());
        assert!(choose(&both, Some("invalid")).is_err());
        let duplicate = [both[0].clone(), both[0].clone()];
        assert!(choose(&duplicate, Some(&both[0].id)).is_err());
    }
}
