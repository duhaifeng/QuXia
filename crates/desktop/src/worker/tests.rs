use super::*;
use std::fs;
use std::time::Instant;

#[test]
fn returning_to_the_same_song_does_not_accept_an_earlier_request() {
    let mut now = Current::default();
    now.select(Some(7));
    let first = now;
    now.select(Some(9));
    now.select(Some(7));
    assert_ne!(first, now);
    let second = now;
    now.select(Some(7));
    assert_ne!(second, now);
}

#[test]
fn readonly_starts_with_catalog_and_settings_and_cannot_delete_or_enrich() {
    let dir = std::env::temp_dir().join(format!("quxia-worker-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let audio = dir.join("song.wav");
    fs::write(&audio, b"fixture").unwrap();
    let db = db::Database::open(&dir.join("library.sqlite")).unwrap();
    let root = db.add_root(dir.to_str().unwrap()).unwrap();
    db.replace_root_tracks(root.id, &[scan::scan_file(&audio).unwrap()])
        .unwrap();
    let track = db.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let playlist = db.create_playlist("播放顺序").unwrap();
    db.add_to_playlist(playlist.id, &[track.id]).unwrap();
    drop(db);

    let (tx, rx, worker) = start(egui::Context::default(), dir.clone(), true);
    let receive = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut seen = [false; 3];
    for _ in 0..3 {
        match receive() {
            Event::Player(player) => {
                assert!(!player.playing);
                seen[0] = true;
            }
            Event::Settings(settings) => {
                assert!(!settings.auto_enrich);
                seen[1] = true;
            }
            Event::Catalog(catalog) => {
                assert_eq!(catalog.tracks[0].path, track.path);
                assert_eq!(catalog.folders[0].root_id, root.id);
                assert_eq!(catalog.members[&playlist.id], [track.id]);
                seen[2] = true;
            }
            _ => panic!("启动时未返回预期状态"),
        }
    }
    assert!(seen.into_iter().all(|value| value));
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(350)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    tx.send(Cmd::Play(vec![track.id], track.id + 1)).unwrap();
    assert!(matches!(receive(), Event::Error(msg) if msg.contains("曲目")));
    let mut tuning = AudioSettings::default();
    tuning.effects.enabled = true;
    tuning.effects.bands[3] = 2.5;
    tx.send(Cmd::Audio {
        settings: tuning.clone(),
        save: false,
    })
    .unwrap();
    tx.send(Cmd::Volume(0.55)).unwrap();
    assert!(matches!(receive(), Event::Player(s) if s.volume == 0.55));
    let persisted = db::Database::open(&dir.join("library.sqlite")).unwrap();
    assert!(!persisted.settings().unwrap().audio.effects.enabled);
    tx.send(Cmd::Audio {
        settings: tuning.clone(),
        save: true,
    })
    .unwrap();
    assert!(matches!(receive(), Event::Player(_)));
    assert_eq!(persisted.settings().unwrap().audio, tuning);
    drop(persisted);
    tx.send(Cmd::Settings(Settings {
        lyrics_visible: false,
        ..Settings::default()
    }))
    .unwrap();
    assert!(matches!(receive(), Event::Settings(s) if !s.auto_enrich && !s.lyrics_visible));
    for cmd in [Cmd::Delete(vec![track.clone()]), Cmd::Enrich(track)] {
        tx.send(cmd).unwrap();
        assert!(matches!(receive(), Event::Error(text) if text.contains("只读")));
    }
    assert_eq!(fs::read(&audio).unwrap(), b"fixture");
    drop(tx);
    worker.join().unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let saved = db::Database::open(&dir.join("library.sqlite"))
        .unwrap()
        .settings()
        .unwrap();
    assert!(!saved.lyrics_visible && !saved.auto_enrich);
    assert_eq!(saved.audio, tuning);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reused_id_or_different_cue_track_is_not_a_write_target() {
    let db = db::Database::open(std::path::Path::new(":memory:")).unwrap();
    let root = db.add_root(".").unwrap();
    let mut row = scan::scan_file(std::path::Path::new("album.wav")).unwrap();
    row.cue_index = Some(1);
    row.cue_path = Some("album.cue".into());
    db.replace_root_tracks(root.id, &[row]).unwrap();
    let original = db.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let mut changed = original.clone();
    changed.title = "人工更正".into();
    assert!(same_target(&original, &changed));
    changed.path = "other.wav".into();
    assert!(!same_target(&original, &changed));
    changed = original.clone();
    changed.cue_index = Some(2);
    assert!(!same_target(&original, &changed));
    changed = original.clone();
    changed.cue_path = Some("other.cue".into());
    assert!(!same_target(&original, &changed));
}

#[test]
fn stale_selection_prevents_deleting_the_whole_batch() {
    let dir = std::env::temp_dir().join(format!("quxia-worker-delete-{}", std::process::id()));
    let music = dir.join("music");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&music).unwrap();
    for name in ["one.wav", "two.wav"] {
        fs::write(music.join(name), b"fixture").unwrap();
    }
    let (tx, rx, worker) = start(egui::Context::default(), dir.clone(), false);
    tx.send(Cmd::AddRoot(music.to_string_lossy().into_owned()))
        .unwrap();
    let mut tracks = loop {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Catalog(catalog) if !catalog.tracks.is_empty() => break catalog.tracks,
            Event::Error(err) => panic!("{err}"),
            _ => {}
        }
    };
    assert_eq!(tracks.len(), 2);
    let prior_path = std::mem::replace(&mut tracks[1].path, "stale.wav".into());
    tx.send(Cmd::Delete(tracks.clone())).unwrap();
    tracks[1].path = prior_path;
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::Error(msg)) if msg.contains("路径"))
    );
    for name in ["one.wav", "two.wav"] {
        assert_eq!(fs::read(music.join(name)).unwrap(), b"fixture");
    }
    let replacement = dir.join("replacement");
    fs::write(&replacement, b"new wav").unwrap();
    fs::rename(replacement, &tracks[1].path).unwrap();
    tx.send(Cmd::Delete(tracks.clone())).unwrap();
    let result = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(result, Event::Error(_)));
    assert_eq!(fs::read(&tracks[0].path).unwrap(), b"fixture");
    assert_eq!(fs::read(&tracks[1].path).unwrap(), b"new wav");
    drop(tx);
    worker.join().unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn partly_failed_delete_refreshes_the_catalog_right_away() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("quxia-worker-partial-{}", std::process::id()));
    let music = dir.join("music");
    let locked = music.join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(music.join("free.wav"), b"fixture").unwrap();
    fs::write(locked.join("stuck.wav"), b"fixture").unwrap();
    let (tx, rx, worker) = start(egui::Context::default(), dir.clone(), false);
    tx.send(Cmd::AddRoot(music.to_string_lossy().into_owned()))
        .unwrap();
    let mut tracks = loop {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Catalog(catalog) if !catalog.tracks.is_empty() => break catalog.tracks,
            Event::Error(err) => panic!("{err}"),
            _ => {}
        }
    };
    tracks.sort_by_key(|track| track.file_name == "stuck.wav");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    // root 运行测试时目录仍然可写。
    let blocked = fs::write(locked.join("probe"), b"").is_err();
    tx.send(Cmd::Delete(tracks)).unwrap();
    let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert!(matches!(first, Event::Error(msg) if msg.contains("stuck.wav")));
        // 目录监视触发的重扫会先发「扫描完成」，这里要的是删除本身带来的刷新。
        assert!(matches!(second, Event::Catalog(catalog)
            if catalog.tracks.len() == 1 && catalog.tracks[0].file_name == "stuck.wav"));
    }
    drop(tx);
    worker.join().unwrap();
    while rx.recv_timeout(Duration::from_secs(5)).is_ok() {}
    fs::remove_dir_all(dir).unwrap();
}

fn library_with_song(name: &str) -> (PathBuf, Library, Track) {
    let dir = std::env::temp_dir().join(format!("quxia-worker-{name}-{}", std::process::id()));
    let music = dir.join("music");
    fs::create_dir_all(&music).unwrap();
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/seek-30s.mp3"
        ),
        music.join("song.mp3"),
    )
    .unwrap();
    let lib = Library::open(dir.join("data")).unwrap();
    lib.add_root(music.to_str().unwrap()).unwrap();
    let track = lib.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    (dir, lib, track)
}

fn links_for(now: Current) -> (Links, Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let (media, _) = mpsc::channel();
    let links = Links {
        shared: Arc::new(Mutex::new(Session {
            now,
            settings: Settings::default(),
        })),
        events: Events(tx, egui::Context::default()),
        media,
        writing: Arc::default(),
    };
    (links, rx)
}

#[test]
fn library_work_does_not_wait_for_the_playback_lock() {
    let (dir, lib, track) = library_with_song("unlocked");
    let (links, rx) = links_for(Current::default());
    let package = dir.join("meta.zip");
    let peer = lib.share().unwrap();
    let id = track.id;
    let held = links.shared.lock().unwrap();
    let worker = {
        let links = links.clone();
        thread::spawn(move || {
            for cmd in [
                Cmd::Like(vec![id], true),
                Cmd::Export(package.clone()),
                Cmd::Import(package),
            ] {
                index::handle(Job::Command(cmd), &peer, &links).unwrap();
            }
        })
    };
    for _ in 0..2 {
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Metadata(_))
        ));
    }
    drop(held);
    worker.join().unwrap();
    assert_eq!(lib.track(id).unwrap().unwrap().stars, 5);
    drop(lib);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn deleting_the_paused_song_from_the_index_clears_playback() {
    let (dir, lib, track) = library_with_song("paused");
    lib.save_playback(track.id, 0).unwrap();
    assert_eq!(lib.restore_playback().unwrap().track_id, Some(track.id));
    let mut now = Current::default();
    now.select(Some(track.id));
    let (links, rx) = links_for(now);
    let peer = lib.share().unwrap();
    let id = track.id;
    assert!(index::handle(Job::Command(Cmd::Delete(vec![track])), &peer, &links).unwrap());
    assert!(matches!(rx.try_recv(), Ok(Event::Player(s)) if s.track_id.is_none()));
    assert_eq!(links.shared.lock().unwrap().now.id, None);
    assert_eq!(lib.player_snapshot().unwrap().track_id, None);
    assert!(lib.track(id).unwrap().is_none());
    drop((lib, peer));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn closing_stops_new_file_writes() {
    let (dir, lib, track) = library_with_song("closing");
    let (links, _rx) = links_for(Current::default());
    *links.writing.lock().unwrap() = true;
    let path = PathBuf::from(&track.path);
    assert!(!index::handle(Job::Command(Cmd::Delete(vec![track])), &lib, &links).unwrap());
    assert!(path.exists());
    drop(lib);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cover_is_downscaled_and_bad_bytes_are_ignored() {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1024, 512)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let cover = thumbnail(bytes.get_ref()).unwrap();
    assert_eq!(cover.size, [512, 256]);
    let mut small = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(40, 20)
        .write_to(&mut small, image::ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(thumbnail(small.get_ref()).unwrap().size, [40, 20]);
    assert!(thumbnail(b"bad cover").is_none());
}

#[test]
fn playback_progress_is_saved_on_a_checkpoint_and_every_few_seconds() {
    let mut saved = PlaybackSave::default();
    let start = Instant::now();
    assert_eq!(
        saved.due(Some(4), 1_000, true, start, false),
        Some((4, 1_000))
    );
    assert_eq!(
        saved.due(Some(4), 1_200, true, start + Duration::from_secs(1), false),
        None
    );
    assert_eq!(
        saved.due(Some(4), 8_000, true, start + Duration::from_secs(5), false),
        Some((4, 8_000))
    );
    assert_eq!(
        saved.due(Some(4), 9_000, false, start + Duration::from_secs(6), true),
        Some((4, 9_000))
    );
    assert_eq!(
        saved.due(None, 0, false, start + Duration::from_secs(7), true),
        None
    );
    assert_eq!(
        saved.due(Some(4), 9_000, false, start + Duration::from_secs(8), true),
        None
    );
    assert_eq!(
        saved.due(Some(9), 0, true, start + Duration::from_secs(9), true),
        Some((9, 0))
    );
}
