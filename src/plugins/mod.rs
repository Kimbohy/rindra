//! The application walks directories. Only the sibling worker opens modules.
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
}
