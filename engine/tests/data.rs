//! A city's data folder (`data`): its versions noticed, and one loaded.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use engine::data::{self, Current};

/// A folder of its own for a test, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("engine-data-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("versions")).unwrap();
        Folder(path)
    }

    fn version(&self, name: &str) -> PathBuf {
        let path = self.0.join("versions").join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Points `current` to a version as an update does: a new link renamed over the old one.
    fn switch(&self, name: &str) {
        let new = self.0.join("current.new");
        symlink(Path::new("versions").join(name), &new).unwrap();
        fs::rename(&new, self.0.join("current")).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_new_version_is_noticed_once() {
    let folder = Folder::new("noticed");
    folder.version("one");
    folder.version("two");
    folder.switch("one");
    let mut current = Current::new(&folder.0).unwrap();
    assert_eq!(data::name(current.version()), "one");
    assert!(!current.changed().unwrap());

    folder.switch("two");
    assert!(current.changed().unwrap());
    assert_eq!(data::name(current.version()), "two");
    assert!(!current.changed().unwrap(), "said once");

    // Back to the one before: a change like another
    folder.switch("one");
    assert!(current.changed().unwrap());
    assert_eq!(data::name(current.version()), "one");
}

#[test]
fn a_missing_link_is_an_error_that_changes_nothing() {
    let folder = Folder::new("missing");
    let error = Current::new(&folder.0).err().expect("no version yet");
    assert!(error.to_string().contains("current"), "{error}");

    folder.version("one");
    folder.switch("one");
    let mut current = Current::new(&folder.0).unwrap();
    fs::remove_file(folder.0.join("current")).unwrap();
    assert!(current.changed().is_err());
    assert_eq!(data::name(current.version()), "one");
    folder.switch("one");
    assert!(!current.changed().unwrap(), "back as it was");
}

#[test]
fn loading_says_what_a_version_lacks() {
    let folder = Folder::new("lacks");
    let version = folder.version("one");
    let city = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cities/toulouse.toml");
    let error = data::load(&city, &version).err().unwrap().to_string();
    assert!(error.contains("one/osm.pbf"), "{error}");
    let error = data::load(&folder.0.join("no.toml"), &version).err();
    assert!(error.unwrap().to_string().contains("no.toml"));
}
