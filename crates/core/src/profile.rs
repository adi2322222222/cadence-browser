use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often to try deleting a folder. On Windows a file can't be deleted while the engine is
/// still closing it.
const DELETE_ATTEMPTS: u32 = 40;
const DELETE_PAUSE: Duration = Duration::from_millis(50);

/// A folder for everything the engine writes to disk while the browser runs.
///
/// It is deleted when the browser closes. If the browser was killed, the next one to start
/// deletes it.
pub struct TemporaryProfile {
    folder: PathBuf,
    /// Locked for as long as this browser runs, so that no other one deletes the folder.
    lock: Option<File>,
}

impl TemporaryProfile {
    /// Deletes what earlier browsers left in `root` and makes a new folder there.
    pub fn create(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        // Only one browser at a time may clean up or make a folder.
        let turn = File::create(root.join("turn"))?;
        turn.lock()?;
        delete_leftovers(root)?;

        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let folder = root.join(format!("{}-{time}", std::process::id()));
        let lock = File::create_new(lock_path(&folder))?;
        lock.lock()?;
        fs::create_dir(&folder)?;
        Ok(Self { folder, lock: Some(lock) })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for TemporaryProfile {
    fn drop(&mut self) {
        for _ in 0..DELETE_ATTEMPTS {
            if delete_folder(&self.folder).is_ok() {
                self.lock = None;
                let _ = fs::remove_file(lock_path(&self.folder));
                return;
            }
            thread::sleep(DELETE_PAUSE);
        }
        // The next browser to start deletes whatever is left.
    }
}

/// Deletes the folders of browsers that no longer run.
fn delete_leftovers(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "lock") {
            continue;
        }
        let Ok(lock) = File::open(&path) else { continue };
        if lock.try_lock().is_err() {
            // Its browser is still running.
            continue;
        }
        // Keep the lock file if this fails, so that a later browser tries again.
        if delete_folder(&path.with_extension("")).is_ok() {
            drop(lock);
            let _ = fs::remove_file(&path);
        }
    }
    Ok(())
}

fn delete_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn lock_path(folder: &Path) -> PathBuf {
    folder.with_extension("lock")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of everything in `root`, apart from the file that browsers take turns with.
    fn contents(root: &Path) -> Vec<String> {
        let entries = fs::read_dir(root).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name != "turn").collect()
    }

    #[test]
    fn closing_deletes_everything() {
        let root = tempfile::tempdir().unwrap();
        let profile = TemporaryProfile::create(root.path()).unwrap();
        fs::create_dir(profile.folder().join("site")).unwrap();
        fs::write(profile.folder().join("site/data"), "marker").unwrap();
        drop(profile);
        assert_eq!(contents(root.path()), Vec::<String>::new());
    }

    #[test]
    fn starting_deletes_what_a_killed_browser_left() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("1-1")).unwrap();
        fs::write(root.path().join("1-1/data"), "marker").unwrap();
        fs::write(root.path().join("1-1.lock"), "").unwrap();
        let profile = TemporaryProfile::create(root.path()).unwrap();
        assert!(!root.path().join("1-1").exists());
        assert_eq!(contents(root.path()).len(), 2);
        drop(profile);
    }

    #[test]
    fn starting_leaves_a_running_browser_alone() {
        let root = tempfile::tempdir().unwrap();
        let first = TemporaryProfile::create(root.path()).unwrap();
        let second = TemporaryProfile::create(root.path()).unwrap();
        assert_ne!(first.folder(), second.folder());
        assert!(first.folder().exists() && second.folder().exists());
    }
}
