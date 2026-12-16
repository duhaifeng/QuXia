use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, ModifyKind, RemoveKind};
use notify::EventKind;
use quxia_core::watch::{library_changed, FolderWatch};
use std::fs::{self, File};
use std::io::Read;
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn read_and_open_events_do_not_count_as_library_changes() {
    assert!(!library_changed(&EventKind::Access(AccessKind::Open(
        AccessMode::Any
    ))));
    assert!(!library_changed(&EventKind::Access(AccessKind::Close(
        AccessMode::Read
    ))));
    assert!(!library_changed(&EventKind::Modify(ModifyKind::Metadata(
        notify::event::MetadataKind::Any
    ))));
}

#[test]
fn writes_and_renames_count_as_library_changes() {
    assert!(library_changed(&EventKind::Create(CreateKind::File)));
    assert!(library_changed(&EventKind::Remove(RemoveKind::File)));
    assert!(library_changed(&EventKind::Modify(ModifyKind::Data(
        DataChange::Any
    ))));
    assert!(library_changed(&EventKind::Access(AccessKind::Close(
        AccessMode::Write
    ))));
}

#[test]
fn opening_a_watched_file_does_not_request_rescan() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.wav");
    fs::write(&path, b"RIFF").unwrap();
    let watch = FolderWatch::start(&[dir.path()]).unwrap();
    let mut file = File::open(&path).unwrap();
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).unwrap();
    drop(file);
    assert!(!watch.wait_debounced(Duration::from_millis(800)));
}

#[test]
fn writing_a_watched_file_requests_rescan() {
    let dir = tempdir().unwrap();
    let watch = FolderWatch::start(&[dir.path()]).unwrap();
    fs::write(dir.path().join("new.wav"), b"RIFF").unwrap();
    assert!(watch.wait_debounced(Duration::from_secs(2)));
}
