//! Files of the browsers that are changed while the browser does not run.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use hp_platform::files::replace;
use serde_json::{Map, Value};

/// Sets the values at paths such as `profile.exit_type` and keeps the rest.
pub fn patch_json(path: &Path, values: &[(&str, Value)]) -> io::Result<()> {
    change_json(path, |document| {
        for (at, value) in values {
            let at: Vec<&str> = at.split('.').collect();
            set(document, &at, value.clone());
        }
    })
}

/// A file nobody can read any more is put aside and begun anew.
pub fn change_json(path: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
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
    change(&mut document);
    replace(path, &serde_json::to_vec(&document)?)
}

/// Sets the value under these names, one inside the other.
pub fn set(document: &mut Map<String, Value>, at: &[&str], value: Value) {
    let Some((first, rest)) = at.split_first() else {
        return;
    };
    if rest.is_empty() {
        document.insert((*first).to_owned(), value);
        return;
    }
    let inner = document.entry(*first).or_insert(Value::Null);
    if !inner.is_object() {
        *inner = Value::Object(Map::new());
    }
    if let Value::Object(inner) = inner {
        set(inner, rest, value);
    }
}

/// Takes the lines about these preferences out of `prefs.js` of Firefox.
pub fn drop_prefs(path: &Path, names: &[&str]) -> io::Result<()> {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let about = |line: &[u8]| {
        let name = line
            .strip_prefix(b"user_pref(\"")?
            .split(|byte| *byte == b'"');
        let name = std::str::from_utf8(name.into_iter().next()?).ok()?;
        names.contains(&name).then_some(())
    };
    let kept: Vec<u8> = text
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|line| about(line).is_none())
        .flatten()
        .copied()
        .collect();
    if kept == text {
        return Ok(());
    }
    replace(path, &kept)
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
        // Not all of it has to be UTF-8.
        let text = b"// \xcc\r\nuser_pref(\"a.b\", 1);\r\nuser_pref(\"a.b.c\", \"a.b\");\r\n";
        fs::write(&path, text).unwrap();
        drop_prefs(&path, &["a.b"]).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            b"// \xcc\r\nuser_pref(\"a.b.c\", \"a.b\");\r\n"
        );
    }
}
