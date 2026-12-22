//! Files of the browsers that are changed while the browser does not run.

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;

use serde_json::{Map, Value};

/// Replaces the file at once or leaves it as it was.
pub fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".hp-new");
    let new = path.with_file_name(name);
    let mut file = fs::File::create(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)
}

/// Sets the values at paths such as `profile.exit_type` and keeps the rest. A file nobody can
/// read any more is put aside and begun anew.
pub fn patch_json(path: &Path, values: &[(&str, Value)]) -> io::Result<()> {
    let mut document = match fs::read(path) {
        Ok(bytes) => {
            if let Ok(Value::Object(document)) = serde_json::from_slice(&bytes) {
                document
            } else {
                tracing::warn!("the settings of a browser are damaged");
                fs::rename(path, path.with_extension("hp-broken"))?;
                Map::new()
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e),
    };
    for (path, value) in values {
        set(&mut document, path, value.clone());
    }
    write(path, &serde_json::to_vec(&document)?)
}

fn set(document: &mut Map<String, Value>, path: &str, value: Value) {
    let Some((first, rest)) = path.split_once('.') else {
        document.insert(path.to_owned(), value);
        return;
    };
    let inner = document.entry(first).or_insert(Value::Null);
    if !inner.is_object() {
        *inner = Value::Object(Map::new());
    }
    if let Value::Object(inner) = inner {
        set(inner, rest, value);
    }
}

/// Takes the lines about these preferences out of `prefs.js` of Firefox.
pub fn drop_prefs(path: &Path, names: &[&str]) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let about = |line: &str| {
        let name = line.strip_prefix("user_pref(\"")?.split('"').next()?;
        names.contains(&name).then_some(())
    };
    let kept: String = text
        .split_inclusive('\n')
        .filter(|line| about(line).is_none())
        .collect();
    if kept == text {
        return Ok(());
    }
    write(path, kept.as_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_patch_keeps_what_it_does_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Preferences");
        let patch = [("profile.exit_type", json!("Normal")), ("top", json!(1))];
        patch_json(&path, &patch).unwrap();
        let read =
            |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
        assert_eq!(
            read(&path),
            json!({ "profile": { "exit_type": "Normal" }, "top": 1 })
        );

        fs::write(
            &path,
            br#"{"profile":{"exit_type":"Crashed","name":"x"},"a":[1]}"#,
        )
        .unwrap();
        patch_json(&path, &patch).unwrap();
        assert_eq!(
            read(&path),
            json!({ "profile": { "exit_type": "Normal", "name": "x" }, "top": 1, "a": [1] })
        );
    }

    #[test]
    fn a_damaged_file_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Preferences");
        fs::write(&path, b"{ not json").unwrap();
        patch_json(&path, &[("a", json!(true))]).unwrap();
        assert_eq!(fs::read(&path).unwrap(), br#"{"a":true}"#);
        assert_eq!(
            fs::read(dir.path().join("Preferences.hp-broken")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn preferences_are_dropped_by_their_whole_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.js");
        drop_prefs(&path, &["a.b"]).unwrap();
        assert!(!path.exists());
        let text = "// Mozilla\r\nuser_pref(\"a.b\", 1);\r\nuser_pref(\"a.b.c\", \"a.b\");\r\n";
        fs::write(&path, text).unwrap();
        drop_prefs(&path, &["a.b"]).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "// Mozilla\r\nuser_pref(\"a.b.c\", \"a.b\");\r\n"
        );
    }
}
