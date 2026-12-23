//! Plays the recorded input in `crates/component/tests/behavior-paths`. Its README describes the
//! files.

use std::path::Path;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Plays every file of `rule`. `start` turns what a file says apart from its steps into a player.
/// `run` gives the player a step and returns what the step's `expect` describes.
#[track_caller]
pub(super) fn play<File: DeserializeOwned, Step: DeserializeOwned, Player>(
    rule: &str,
    start: impl Fn(File) -> Player,
    run: impl Fn(&mut Player, Step) -> Value,
) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../component/tests/behavior-paths")
        .join(rule);
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert!(!files.is_empty());

    let mut failures = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut file: Map<String, Value> =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(file.remove("version"), Some(Value::from(1)), "{name}");
        let title = file.remove("name").expect("a file has a name");
        file.remove("source");
        let steps = file.remove("steps").expect("a file has steps");

        let mut player = start(read(&name, Value::Object(file)));
        for mut step in serde_json::from_value::<Vec<Map<String, Value>>>(steps).unwrap() {
            let at = step["at"].clone();
            let expect = step.remove("expect").unwrap_or_default();
            let got = run(&mut player, read(&name, Value::Object(step)));
            for (key, expected) in expect.as_object().into_iter().flatten() {
                // Numbers compare as doubles, so 364 and 364.0 are equal.
                let equal = match (expected.as_f64(), got[key].as_f64()) {
                    (Some(expected), Some(got)) => expected == got,
                    _ => *expected == got[key],
                };
                if !equal {
                    failures.push(format!(
                        "{name} ({title}) at {at}: expected {key} {expected}, got {}",
                        got[key]
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

fn read<T: DeserializeOwned>(name: &str, value: Value) -> T {
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{name}: {error}"))
}
