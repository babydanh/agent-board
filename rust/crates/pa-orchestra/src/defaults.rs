//! `defaults.json`, beside `orchestra.json`: what a new session starts from.

use std::io;
use std::path::Path;

use crate::contract::defaults::Defaults;
use crate::store;

pub(crate) const FILE: &str = "defaults.json";
const BAD_MODEL: &str = "Tên model không hợp lệ";
const MAX_MODEL: usize = 100;

/// A model's name goes on a command line: a name, never something read as a flag.
pub(crate) fn model(name: &str) -> Result<String, &'static str> {
    let fits = |c: char| c.is_ascii_alphanumeric() || "._-:/[]@".contains(c);
    let named = name.starts_with(|c: char| c.is_ascii_alphanumeric());
    if !named || name.len() > MAX_MODEL || !name.chars().all(fits) {
        return Err(BAD_MODEL);
    }
    Ok(name.to_owned())
}

/// What was saved; the app's own when there is nothing readable.
pub(crate) fn load(path: &Path) -> Defaults {
    let text = std::fs::read(path).ok();
    let saved = text.and_then(|text| serde_json::from_slice::<Defaults>(&text).ok());
    saved.unwrap_or_default()
}

pub(crate) fn save(path: &Path, defaults: &Defaults) -> io::Result<()> {
    let text = serde_json::to_string(defaults).map_err(io::Error::other)?;
    store::put(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_a_word_about_full_rights_has_them_on() {
        let dir = std::env::temp_dir().join(format!("pa-defaults-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        assert!(load(&file).full_rights, "no file");
        for ask in [true, false] {
            std::fs::write(&file, format!("{{\"askPlan\":{ask},\"keepAwake\":true}}")).unwrap();
            let read = load(&file);
            assert_eq!((read.full_rights, read.ask_plan), (true, ask));
        }
        let off = Defaults {
            full_rights: false,
            ..Defaults::default()
        };
        save(&file, &off).unwrap();
        assert_eq!(load(&file), off);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
