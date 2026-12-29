use quxia_core::db::Database;
use quxia_core::enrich::Enrichment;
use quxia_core::library::Library;
use quxia_core::scan::scan_root;
use quxia_core::tags::{read_tags, write_tags};
use quxia_core::types::{LyricsPayload, TagEdit, TrackQuery};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write_wav(path: &Path) {
    let sample_rate = 8000u32;
    let samples: u32 = 800;
    let data_size = samples * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    bytes.resize(bytes.len() + data_size as usize, 0);
    fs::write(path, bytes).unwrap();
}

#[test]
fn scans_folder_and_reads_filename_guess() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(music.join("Album")).unwrap();
    write_wav(&music.join("Album").join("Singer - Song.wav"));
    fs::write(
        music.join("Album").join("Singer - Song.lrc"),
        "[00:00.00]hello\n",
    )
    .unwrap();

    let library = Library::open(dir.path().join("data")).unwrap();
    let root = library.add_root(music.to_str().unwrap()).unwrap();
    let tracks = library
        .query_tracks(&TrackQuery {
            view: "folder".into(),
            root_id: Some(root.id),
            folder: Some(music.join("Album").to_string_lossy().to_string()),
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "Song");
    assert_eq!(tracks[0].artist, "Singer");
    assert!(tracks[0].has_lyrics);

    let lyrics = library.lyrics_for(tracks[0].id).unwrap();
    assert_eq!(lyrics.lines[0].text, "hello");
}

#[test]
fn expands_cue_sheet_into_tracks() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    write_wav(&music.join("album.wav"));
    fs::write(
        music.join("album.cue"),
        "TITLE \"Album\"\nFILE \"album.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:05:00\n",
    )
    .unwrap();

    let library = Library::open(dir.path().join("data")).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let tracks = library
        .query_tracks(&TrackQuery {
            view: "all".into(),
            ..TrackQuery::default()
        })
        .unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].title, "One");
    assert_eq!(tracks[1].title, "Two");
    assert_eq!(tracks[1].start_ms, 5000);
}

#[test]
fn queue_keeps_view_order_and_rejects_a_missing_start_track() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    write_wav(&music.join("first.wav"));
    write_wav(&music.join("second.wav"));
    let lib = Library::open(dir.path().join("data")).unwrap();
    lib.add_root(music.to_str().unwrap()).unwrap();
    let songs = lib.query_tracks(&TrackQuery::default()).unwrap();
    let ids = [songs[1].id, i64::MAX, songs[0].id];
    assert!(lib.play_tracks(&ids, Some(i64::MAX)).is_err());
    let db = Database::open(&lib.data_dir().join("library.sqlite")).unwrap();
    let tracks = db.queue_tracks(&ids).unwrap();
    assert_eq!(
        tracks.iter().map(|track| track.id).collect::<Vec<_>>(),
        [ids[0], ids[2]]
    );
}

#[test]
fn edited_song_moves_with_lyrics_and_can_be_deleted() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    let target = music.join("Album");
    fs::create_dir_all(&target).unwrap();
    write_wav(&music.join("old.wav"));
    fs::write(music.join("old.lrc"), "words").unwrap();
    let lib = Library::open(dir.path().join("data")).unwrap();
    lib.add_root(music.to_str().unwrap()).unwrap();
    let id = lib.query_tracks(&TrackQuery::default()).unwrap()[0].id;
    lib.update_tags(
        id,
        TagEdit {
            title: Some("新标题".into()),
            artist: None,
            album: None,
            album_artist: None,
            track_number: Some(5),
            disc_number: None,
            year: None,
            genre: None,
        },
    )
    .unwrap();
    lib.rename_track(id, Some("new.wav".into())).unwrap();
    lib.move_track(id, target.to_str().unwrap()).unwrap();
    assert_eq!(
        read_tags(&target.join("new.wav")).unwrap().title.as_deref(),
        Some("新标题")
    );
    assert_eq!(fs::read_to_string(target.join("new.lrc")).unwrap(), "words");
    lib.delete_tracks(&[id], true).unwrap();
    assert!(!target.join("new.wav").exists() && !target.join("new.lrc").exists());
    assert!(lib.track(id).unwrap().is_none());
}

#[test]
fn rescan_keeps_song_and_cue_ids_playlist_order_and_cached_lyrics() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let db = Database::open(&dir.path().join("library.sqlite")).unwrap();
    let root = db.add_root(music.to_str().unwrap()).unwrap();
    write_wav(&music.join("single.wav"));
    write_wav(&music.join("album.wav"));
    fs::write(
        music.join("album.cue"),
        "FILE \"album.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:05:00\n",
    )
    .unwrap();
    let mut scan = scan_root(&music).unwrap();
    db.replace_root_tracks(root.id, &scan).unwrap();
    let original = db.query_tracks(&TrackQuery::default()).unwrap();
    let single = original.iter().find(|t| t.cue_index.is_none()).unwrap();
    let second = original.iter().find(|t| t.cue_index == Some(2)).unwrap();
    let list = db.create_playlist("list").unwrap();
    db.add_to_playlist(list.id, &[single.id, second.id])
        .unwrap();
    db.save_lyrics(
        second.id,
        &LyricsPayload {
            source: "local".into(),
            lines: vec![],
            plain: "second only".into(),
        },
    )
    .unwrap();

    scan.rotate_left(1);
    scan.iter_mut()
        .find(|t| t.cue_index == Some(2))
        .unwrap()
        .title = "Updated".into();
    db.replace_root_tracks(root.id, &scan).unwrap();
    for old in original {
        let current = db.track(old.id).unwrap().unwrap();
        assert_eq!((current.path, current.cue_index), (old.path, old.cue_index));
    }
    let tracks = db
        .query_tracks(&TrackQuery {
            view: "playlist".into(),
            playlist_id: Some(list.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(tracks[0].file_name, "single.wav");
    assert_eq!(tracks[1].title, "Updated");
    assert!(tracks[1].has_lyrics);
    assert_eq!(
        db.load_lyrics(tracks[1].id).unwrap().unwrap().1,
        "second only"
    );
}

#[test]
fn failed_traversal_preserves_playlist_and_cached_lyrics() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    let album = music.join("album");
    fs::create_dir_all(&album).unwrap();
    write_wav(&album.join("song.wav"));
    let lib = Library::open(dir.path().join("data")).unwrap();
    let root = lib.add_root(music.to_str().unwrap()).unwrap();
    let song = lib.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let list = lib.create_playlist("歌单").unwrap();
    lib.add_to_playlist(list.id, &[song.id]).unwrap();
    let db = Database::open(&lib.data_dir().join("library.sqlite")).unwrap();
    db.save_lyrics(
        song.id,
        &LyricsPayload {
            source: "local".into(),
            plain: "原歌词".into(),
            lines: vec![],
        },
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::metadata(&album).unwrap().permissions();
        fs::set_permissions(&album, fs::Permissions::from_mode(0o000)).unwrap();
        // root 运行测试时可能仍然可读。
        let inaccessible = fs::read_dir(&album).is_err();
        let partial = lib.rescan_root(root.id);
        fs::set_permissions(&album, permissions).unwrap();
        if inaccessible {
            assert!(partial.is_err());
        }
    }
    let offline = dir.path().join("offline");
    fs::rename(&music, &offline).unwrap();
    let attempted = lib.rescan_root(root.id);
    fs::rename(offline, &music).unwrap();
    lib.rescan_root(root.id).unwrap();
    assert_eq!(lib.playlists().unwrap()[0].count, 1);
    assert_eq!(lib.lyrics_for(song.id).unwrap().plain, "原歌词");
    assert!(attempted.is_err());
}

#[test]
fn enrichment_rejects_another_file_at_the_same_path_after_rescan() {
    let dir = tempdir().unwrap();
    let song = dir.path().join("song.wav");
    write_wav(&song);
    let lib = Library::open(dir.path().join("data")).unwrap();
    let root = lib.add_root(dir.path().to_str().unwrap()).unwrap();
    let before = lib.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let replacement = dir.path().join("replacement.wav");
    write_wav(&replacement);
    fs::rename(replacement, &song).unwrap();
    lib.rescan_root(root.id).unwrap();
    let found = Enrichment {
        lyrics: Some("旧歌歌词".into()),
        ..Default::default()
    };
    assert!(lib.apply_enrichment(before, found, true).is_err());
    assert!(!song.with_extension("lrc").exists());
    assert!(read_tags(&song).unwrap().lyrics.is_none());
}

#[test]
fn empty_rescan_retires_ids_and_removes_only_missing_associations() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("library.sqlite");
    let db = Database::open(&db_path).unwrap();
    let root = db.add_root(dir.path().to_str().unwrap()).unwrap();
    write_wav(&dir.path().join("old.wav"));
    db.replace_root_tracks(root.id, &scan_root(dir.path()).unwrap())
        .unwrap();
    let old = db.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let list = db.create_playlist("list").unwrap();
    db.add_to_playlist(list.id, &[old.id]).unwrap();
    db.save_lyrics(
        old.id,
        &LyricsPayload {
            source: "local".into(),
            lines: vec![],
            plain: "old".into(),
        },
    )
    .unwrap();
    fs::remove_file(&old.path).unwrap();
    db.replace_root_tracks(root.id, &[]).unwrap();
    drop(db);

    let db = Database::open(&db_path).unwrap();
    write_wav(&dir.path().join("new.wav"));
    db.replace_root_tracks(root.id, &scan_root(dir.path()).unwrap())
        .unwrap();
    assert!(db.track(old.id).unwrap().is_none());
    assert!(db.load_lyrics(old.id).unwrap().is_none());
    assert_eq!(db.playlists().unwrap()[0].count, 0);
}

#[test]
fn late_scan_cannot_replace_another_root_after_removal() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("library.sqlite")).unwrap();
    let first = db.add_root(dir.path().to_str().unwrap()).unwrap();
    write_wav(&dir.path().join("song.wav"));
    let scan = scan_root(dir.path()).unwrap();
    db.replace_root_tracks(first.id, &scan).unwrap();
    let old = db.query_tracks(&TrackQuery::default()).unwrap().remove(0);
    let list = db.create_playlist("list").unwrap();
    db.add_to_playlist(list.id, &[old.id]).unwrap();
    db.remove_root(first.id).unwrap();
    let second = db.add_root(dir.path().to_str().unwrap()).unwrap();
    db.replace_root_tracks(second.id, &scan).unwrap();
    assert!(db.replace_root_tracks(first.id, &[]).is_err());
    assert_eq!(db.query_tracks(&TrackQuery::default()).unwrap().len(), 1);
    assert!(db.track(old.id).unwrap().is_none());
    assert_eq!(db.playlists().unwrap()[0].count, 0);
}

#[test]
fn stale_enrichment_rejects_mismatched_path_cue_or_removed_song_before_writing() {
    let dir = tempdir().unwrap();
    let song = dir.path().join("old.wav");
    write_wav(&song);
    let library = Library::open(dir.path().join("data")).unwrap();
    let root = library.add_root(dir.path().to_str().unwrap()).unwrap();
    let old = library
        .query_tracks(&TrackQuery::default())
        .unwrap()
        .remove(0);
    let found = Enrichment {
        lyrics: Some("stale".into()),
        ..Default::default()
    };
    let mut wrong_cue = old.clone();
    wrong_cue.cue_index = Some(1);
    assert!(library
        .apply_enrichment(wrong_cue, found.clone(), true)
        .is_err());
    let renamed = library
        .rename_track(old.id, Some("new.wav".into()))
        .unwrap();
    write_wav(&song);
    assert!(library.apply_enrichment(old, found.clone(), true).is_err());
    fs::remove_file(&renamed.path).unwrap();
    library.rescan_root(root.id).unwrap();
    assert!(library.apply_enrichment(renamed, found, true).is_err());
    assert!(!song.with_extension("lrc").exists());
    assert!(!dir.path().join("new.lrc").exists());
}

#[test]
fn enrichment_rechecks_local_edits_and_only_fills_missing_fields() {
    let dir = tempdir().unwrap();
    let song = dir.path().join("song.wav");
    write_wav(&song);
    let library = Library::open(dir.path().join("data")).unwrap();
    library.add_root(dir.path().to_str().unwrap()).unwrap();
    let old = library
        .query_tracks(&TrackQuery::default())
        .unwrap()
        .remove(0);
    write_tags(
        &song,
        &TagEdit {
            artist: Some("Local artist".into()),
            title: None,
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
        },
    )
    .unwrap();
    fs::write(song.with_extension("lrc"), "Local lyrics").unwrap();
    fs::write(dir.path().join("cover.jpg"), b"local").unwrap();
    let found = Enrichment {
        artist: Some("Online artist".into()),
        album: Some("Online album".into()),
        lyrics: Some("Online lyrics".into()),
        cover: Some(vec![1, 2, 3]),
        ..Default::default()
    };
    let updated = library.apply_enrichment(old, found, true).unwrap();
    assert_eq!(updated.artist, "Local artist");
    assert_eq!(updated.album, "Online album");
    assert!(updated.has_lyrics && updated.has_cover);
    let tags = read_tags(&song).unwrap();
    assert_eq!(tags.artist.as_deref(), Some("Local artist"));
    assert_eq!(tags.album.as_deref(), Some("Online album"));
    assert!(tags.cover.is_none() && tags.lyrics.is_none());
    assert_eq!(
        fs::read_to_string(song.with_extension("lrc")).unwrap(),
        "Local lyrics"
    );
}

#[test]
fn restored_queue_keeps_the_songs_around_the_current_one() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    for name in ["a.wav", "b.wav", "c.wav"] {
        write_wav(&music.join(name));
    }
    let data = dir.path().join("data");
    let library = Library::open(data.clone()).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let ids: Vec<i64> = library
        .query_tracks(&TrackQuery {
            sort: Some("file_name".into()),
            ..TrackQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|track| track.id)
        .collect();
    assert_eq!(ids.len(), 3);
    library.play_tracks(&ids, Some(ids[1])).unwrap();
    library.save_playback(ids[1], 0).unwrap();
    drop(library);

    let library = Library::open(data).unwrap();
    let snapshot = library.restore_playback().unwrap();
    assert_eq!(snapshot.track_id, Some(ids[1]));
    assert_eq!(snapshot.queue, ids);
    assert_eq!(snapshot.queue_index, Some(1));
    assert!(!snapshot.playing);
    assert_eq!(library.next_track().unwrap().track_id, Some(ids[2]));
    assert_eq!(library.prev_track().unwrap().track_id, Some(ids[1]));
    assert_eq!(library.prev_track().unwrap().track_id, Some(ids[0]));
}

#[test]
fn restored_queue_skips_a_song_removed_before_restart() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    for name in ["a.wav", "b.wav", "c.wav"] {
        write_wav(&music.join(name));
    }
    let data = dir.path().join("data");
    let library = Library::open(data.clone()).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let ids: Vec<i64> = library
        .query_tracks(&TrackQuery {
            sort: Some("file_name".into()),
            ..TrackQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|track| track.id)
        .collect();
    library.play_tracks(&ids, Some(ids[1])).unwrap();
    library.save_playback(ids[1], 0).unwrap();
    library.delete_tracks(&[ids[0]], false).unwrap();
    drop(library);

    let library = Library::open(data).unwrap();
    let snapshot = library.restore_playback().unwrap();
    assert_eq!(snapshot.queue, vec![ids[1], ids[2]]);
    assert_eq!(snapshot.track_id, Some(ids[1]));
    assert_eq!(library.next_track().unwrap().track_id, Some(ids[2]));
}

#[test]
fn playback_progress_is_kept_until_the_song_disappears() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let db = Database::open(&data.join("library.sqlite")).unwrap();
    assert!(db.playback().unwrap().is_none());
    db.save_playback(Some(3), 15_250, &[]).unwrap();
    drop(db);
    let db = Database::open(&data.join("library.sqlite")).unwrap();
    assert_eq!(db.playback().unwrap(), Some((3, 15_250, Vec::new())));
    drop(db);
    let lib = Library::open(data.clone()).unwrap();
    let snapshot = lib.restore_playback().unwrap();
    assert_eq!(snapshot.track_id, None);
    drop(lib);
    assert!(Database::open(&data.join("library.sqlite"))
        .unwrap()
        .playback()
        .unwrap()
        .is_none());
}

#[test]
fn liking_writes_five_stars_and_cue_likes_survive_rescan() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    let plain = music.join("plain.wav");
    write_wav(&plain);
    write_wav(&music.join("album.wav"));
    fs::write(
        music.join("album.cue"),
        "TITLE \"Album\"\nFILE \"album.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:05:00\n",
    )
    .unwrap();

    let library = Library::open(dir.path().join("data")).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let tracks = library.query_tracks(&TrackQuery::default()).unwrap();
    let plain_id = tracks
        .iter()
        .find(|track| track.file_name == "plain.wav")
        .unwrap()
        .id;
    let one_id = tracks.iter().find(|track| track.title == "One").unwrap().id;
    let two_id = tracks.iter().find(|track| track.title == "Two").unwrap().id;

    library.set_liked(plain_id, true).unwrap();
    library.set_liked(one_id, true).unwrap();
    let written = read_tags(&plain).unwrap();
    assert_eq!(written.stars, 5);
    assert!(written.stars_from_file);
    assert_eq!(read_tags(&music.join("album.wav")).unwrap().stars, 0);

    library.rescan_all().unwrap();
    let tracks = library.query_tracks(&TrackQuery::default()).unwrap();
    let stars = |id| tracks.iter().find(|track| track.id == id).unwrap().stars;
    assert_eq!(stars(plain_id), 5);
    assert_eq!(stars(one_id), 5);
    assert_eq!(stars(two_id), 0);

    library.set_liked(plain_id, false).unwrap();
    assert_eq!(read_tags(&plain).unwrap().stars, 0);
    assert_eq!(library.track(plain_id).unwrap().unwrap().stars, 0);
}

#[cfg(unix)]
#[test]
fn failed_delete_only_keeps_the_song_that_is_still_on_disk() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    let locked = music.join("locked");
    fs::create_dir_all(&locked).unwrap();
    write_wav(&music.join("free.wav"));
    write_wav(&locked.join("stuck.wav"));
    let lib = Library::open(dir.path().join("data")).unwrap();
    lib.add_root(music.to_str().unwrap()).unwrap();
    let tracks = lib.query_tracks(&TrackQuery::default()).unwrap();
    let id_of = |name: &str| tracks.iter().find(|t| t.file_name == name).unwrap().id;
    let (free, stuck) = (id_of("free.wav"), id_of("stuck.wav"));
    lib.play_tracks(&[free, stuck], Some(stuck)).unwrap();

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    // root 运行测试时目录仍然可写。
    let blocked = fs::write(locked.join("probe"), b"").is_err();
    let result = lib.delete_tracks(&[stuck, free], true);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if !blocked {
        return;
    }
    let err = result.unwrap_err().to_string();
    assert!(err.contains("1 首") && err.contains("stuck.wav"), "{err}");
    assert!(!music.join("free.wav").exists() && locked.join("stuck.wav").exists());
    assert!(lib.track(free).unwrap().is_none());
    assert!(lib.track(stuck).unwrap().is_some());
    assert_eq!(lib.player_snapshot().unwrap().queue, [stuck]);
}

#[cfg(target_os = "linux")]
#[test]
fn song_and_lyrics_move_to_another_filesystem() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempdir().unwrap();
    let Ok(other) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    if fs::metadata(dir.path()).unwrap().dev() == fs::metadata(other.path()).unwrap().dev() {
        eprintln!("临时目录和 /dev/shm 在同一文件系统，跳过跨盘移动测试");
        return;
    }
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let song = music.join("song.wav");
    write_wav(&song);
    fs::write(music.join("song.lrc"), "words").unwrap();
    let lib = Library::open(dir.path().join("data")).unwrap();
    lib.add_root(music.to_str().unwrap()).unwrap();
    let id = lib.query_tracks(&TrackQuery::default()).unwrap()[0].id;
    // 先改一次标签，留下记录文件身份的旁路文件。
    lib.set_liked(id, true).unwrap();
    let (bytes, modified) = (
        fs::read(&song).unwrap(),
        fs::metadata(&song).unwrap().modified().unwrap(),
    );

    let moved = lib.move_track(id, other.path().to_str().unwrap()).unwrap();
    let dest = other.path().join("song.wav");
    assert_eq!(Path::new(&moved.path), dest);
    assert_eq!(fs::read(&dest).unwrap(), bytes);
    assert_eq!(fs::metadata(&dest).unwrap().modified().unwrap(), modified);
    assert_eq!(
        fs::read_to_string(other.path().join("song.lrc")).unwrap(),
        "words"
    );
    assert_eq!(fs::read_dir(&music).unwrap().count(), 0, "原目录有残留");
    assert_eq!(
        fs::read_dir(other.path()).unwrap().count(),
        2,
        "目标目录有残留"
    );
}
