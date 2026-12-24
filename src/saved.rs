//! Small files kept between games. Trouble with a file never stops the game, and never loses
//! what is in it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Serialize, de::DeserializeOwned};

/// Reads the file, if there is one, and says where to save from now on. A file that makes no
/// sense is put aside. One that cannot be read may be fine, so it must not be overwritten.
pub fn load<T: DeserializeOwned>(
    path: PathBuf,
    is_known: impl Fn(&T) -> bool,
) -> (Option<T>, Option<PathBuf>) {
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return (None, Some(path)),
        Err(e) => {
            warn!("could not read {}: {e}", path.display());
            return (None, None);
        }
    };
    match serde_json::from_slice::<T>(&text) {
        Ok(saved) if is_known(&saved) => (Some(saved), Some(path)),
        _ => {
            warn!("{} makes no sense; starting afresh", path.display());
            let moved = std::fs::rename(&path, path.with_extension("json.bad")).is_ok();
            (None, moved.then_some(path))
        }
    }
}

/// Writes a new file first, so that there is always a whole one.
pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&new, path)
}

/// A file of this user, by name.
pub fn path(name: &str) -> Option<PathBuf> {
    let from = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let data = if cfg!(target_os = "macos") {
        from("HOME")?.join("Library/Application Support")
    } else {
        from("XDG_DATA_HOME").or_else(|| Some(from("HOME")?.join(".local/share")))?
    };
    Some(data.join("train_sim").join(name))
}

#[cfg(test)]
pub mod test_util {
    use super::*;

    /// A new folder of its own for each test.
    pub fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("train_sim-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
