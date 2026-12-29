use quxia_core::library::Library;
use quxia_core::tags::{read_tags, write_tags};
use quxia_core::types::{ColorScheme, TagEdit, TrackQuery};
use std::fs;
use std::io::Write;
use std::path::Path;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn write_wav(path: &Path, samples: u32) {
    let sample_rate = 8000u32;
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

fn write_edit(path: &Path, edit: TagEdit) {
    write_tags(path, &edit).unwrap();
}

fn blank_edit() -> TagEdit {
    TagEdit {
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
    }
}

fn open_library(root: &Path) -> Library {
    Library::open(root.join("data")).unwrap()
}

fn only_track(lib: &Library) -> quxia_core::Track {
    let tracks = lib.query_tracks(&TrackQuery::default()).unwrap();
    assert_eq!(tracks.len(), 1);
    tracks.into_iter().next().unwrap()
}

#[test]
fn color_scheme_defaults_to_dark_and_roundtrips() {
    let dir = tempdir().unwrap();
    let lib = open_library(dir.path());
    let mut settings = lib.settings().unwrap();
    assert_eq!(settings.scheme, ColorScheme::Dark);
    settings.scheme = ColorScheme::Light;
    lib.save_settings(&settings).unwrap();
    assert_eq!(lib.settings().unwrap().scheme, ColorScheme::Light);
}

#[test]
fn export_then_import_fills_gaps_for_same_song_in_another_folder() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.wav");
    write_wav(&source, 800);
    write_edit(
        &source,
        TagEdit {
            album: Some("Dawn".into()),
            album_artist: Some("Singer".into()),
            track_number: Some(7),
            year: Some(1999),
            genre: Some("Jazz".into()),
            ..blank_edit()
        },
    );
    fs::write(source_dir.join("Singer - Song.lrc"), "[00:01.00]晚上\n").unwrap();
    fs::write(source_dir.join("cover.png"), PNG).unwrap();
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    let exported = source_lib.export_metadata(&package).unwrap();
    assert_eq!(exported.tracks, 1);

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.wav");
    write_wav(&dest, 800);
    write_edit(
        &dest,
        TagEdit {
            title: Some("song".into()),
            artist: Some(" singer ".into()),
            ..blank_edit()
        },
    );
    let dest_lib = open_library(&dir.path().join("dest-data"));
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.filled, 1);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.failed, 0);

    let track = only_track(&dest_lib);
    assert_eq!(track.album, "Dawn");
    assert_eq!(track.album_artist, "Singer");
    assert_eq!(track.track_number, Some(7));
    assert_eq!(track.year, Some(1999));
    assert_eq!(track.genre, "Jazz");
    let tags = read_tags(&dest).unwrap();
    assert_eq!(tags.album.as_deref(), Some("Dawn"));
    assert_eq!(tags.cover.as_deref(), Some(PNG));
    let lyrics = dest_lib.lyrics_for(track.id).unwrap();
    assert_eq!(lyrics.lines[0].text, "晚上");
    assert_eq!(lyrics.lines[0].time_ms, 1000);
}

#[test]
fn import_leaves_existing_lyrics_cover_and_tags() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.wav");
    write_wav(&source, 800);
    write_edit(
        &source,
        TagEdit {
            album: Some("Dawn".into()),
            ..blank_edit()
        },
    );
    fs::write(source_dir.join("Singer - Song.lrc"), "[00:00.00]新词\n").unwrap();
    fs::write(source_dir.join("cover.png"), PNG).unwrap();
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.wav");
    write_wav(&dest, 800);
    write_edit(
        &dest,
        TagEdit {
            title: Some("Song".into()),
            artist: Some("Singer".into()),
            album: Some("Stay".into()),
            genre: Some("已有".into()),
            ..blank_edit()
        },
    );
    fs::write(dest.with_extension("lrc"), "[00:00.00]原词\n").unwrap();
    fs::write(dest_dir.join("cover.png"), b"local-cover").unwrap();
    let dest_lib = open_library(&dir.path().join("dest-data"));
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let before = fs::read(&dest).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.unchanged, 1);
    assert_eq!(report.filled, 0);
    assert_eq!(fs::read(&dest).unwrap(), before);
    assert_eq!(
        fs::read_to_string(dest.with_extension("lrc")).unwrap(),
        "[00:00.00]原词\n"
    );
    assert_eq!(
        fs::read(dest_dir.join("cover.png")).unwrap(),
        b"local-cover"
    );
    assert_eq!(only_track(&dest_lib).album, "Stay");
}

#[test]
fn duplicate_identity_is_skipped_on_either_side() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(source_dir.join("a")).unwrap();
    fs::create_dir_all(source_dir.join("b")).unwrap();
    for folder in ["a", "b"] {
        let path = source_dir.join(folder).join("track.wav");
        write_wav(&path, 800);
        write_edit(
            &path,
            TagEdit {
                title: Some("Song".into()),
                artist: Some("Singer".into()),
                album: Some(folder.into()),
                ..blank_edit()
            },
        );
    }
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.wav");
    write_wav(&dest, 800);
    write_edit(
        &dest,
        TagEdit {
            title: Some("Song".into()),
            artist: Some("Singer".into()),
            ..blank_edit()
        },
    );
    let dest_lib = open_library(&dir.path().join("dest-data"));
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.skipped, 2);
    assert_eq!(report.filled, 0);
    assert!(read_tags(&dest).unwrap().album.is_none());

    let many = dir.path().join("many");
    fs::create_dir_all(many.join("a")).unwrap();
    fs::create_dir_all(many.join("b")).unwrap();
    for folder in ["a", "b"] {
        let path = many.join(folder).join("copy.wav");
        write_wav(&path, 800);
        write_edit(
            &path,
            TagEdit {
                title: Some("Song".into()),
                artist: Some("Singer".into()),
                ..blank_edit()
            },
        );
    }
    let one_source = dir.path().join("one");
    fs::create_dir_all(&one_source).unwrap();
    let one = one_source.join("Singer - Song.wav");
    write_wav(&one, 800);
    write_edit(
        &one,
        TagEdit {
            album: Some("Dawn".into()),
            ..blank_edit()
        },
    );
    let one_lib = open_library(&dir.path().join("one-data"));
    one_lib.add_root(one_source.to_str().unwrap()).unwrap();
    let one_package = dir.path().join("one.zip");
    one_lib.export_metadata(&one_package).unwrap();
    let many_lib = open_library(&dir.path().join("many-data"));
    many_lib.add_root(many.to_str().unwrap()).unwrap();
    let report = many_lib.import_metadata(&one_package).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(report.filled, 0);
}

#[test]
fn duration_window_is_three_seconds_inclusive() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.wav");
    write_wav(&source, 800);
    write_edit(
        &source,
        TagEdit {
            album: Some("Dawn".into()),
            ..blank_edit()
        },
    );
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let near_dir = dir.path().join("near");
    fs::create_dir_all(&near_dir).unwrap();
    let near = near_dir.join("copy.wav");
    write_wav(&near, 24_800);
    write_edit(
        &near,
        TagEdit {
            title: Some("Song".into()),
            artist: Some("Singer".into()),
            ..blank_edit()
        },
    );
    let near_lib = open_library(&dir.path().join("near-data"));
    near_lib.add_root(near_dir.to_str().unwrap()).unwrap();
    assert_eq!(near_lib.import_metadata(&package).unwrap().filled, 1);
    assert_eq!(read_tags(&near).unwrap().album.as_deref(), Some("Dawn"));

    let far_dir = dir.path().join("far");
    fs::create_dir_all(&far_dir).unwrap();
    let far = far_dir.join("copy.wav");
    write_wav(&far, 25_600);
    write_edit(
        &far,
        TagEdit {
            title: Some("Song".into()),
            artist: Some("Singer".into()),
            ..blank_edit()
        },
    );
    let far_lib = open_library(&dir.path().join("far-data"));
    far_lib.add_root(far_dir.to_str().unwrap()).unwrap();
    let report = far_lib.import_metadata(&package).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(report.filled, 0);
    assert!(read_tags(&far).unwrap().album.is_none());
}

#[test]
fn cue_import_stores_lyrics_without_changing_the_audio_file() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.wav");
    write_wav(&source, 800);
    write_edit(
        &source,
        TagEdit {
            album: Some("Dawn".into()),
            genre: Some("Jazz".into()),
            ..blank_edit()
        },
    );
    fs::write(source_dir.join("Singer - Song.lrc"), "[00:00.00]晚上\n").unwrap();
    fs::write(source_dir.join("cover.png"), PNG).unwrap();
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let cue_dir = dir.path().join("cue");
    fs::create_dir_all(&cue_dir).unwrap();
    let audio = cue_dir.join("album.wav");
    write_wav(&audio, 800);
    fs::write(
        cue_dir.join("album.cue"),
        "PERFORMER \"Singer\"\nFILE \"album.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"Song\"\nPERFORMER \"Singer\"\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let before = fs::read(&audio).unwrap();
    let cue_lib = open_library(&dir.path().join("cue-data"));
    cue_lib.add_root(cue_dir.to_str().unwrap()).unwrap();
    let report = cue_lib.import_metadata(&package).unwrap();
    assert_eq!(report.filled, 1);
    assert_eq!(fs::read(&audio).unwrap(), before);
    assert!(!audio.with_extension("lrc").exists());
    assert!(!cue_dir.join("album.wav.lrc").exists());
    let track = only_track(&cue_lib);
    assert_eq!(track.album, "");
    assert_eq!(track.genre, "");
    assert_eq!(cue_lib.lyrics_for(track.id).unwrap().lines[0].text, "晚上");
}

#[test]
fn rejects_unknown_package_version_and_paths_that_leave_the_archive() {
    let dir = tempdir().unwrap();
    let lib = open_library(dir.path());
    let bad = dir.path().join("bad.zip");
    write_manifest_zip(&bad, r#"{"version":2,"tracks":[]}"#, &[]);
    let err = lib.import_metadata(&bad).unwrap_err().to_string();
    assert!(err.contains("无法识别"), "{err}");

    let slipped = dir.path().join("slip.zip");
    write_manifest_zip(
        &slipped,
        r#"{"version":1,"tracks":[{"artist":"Singer","title":"Song","album":"Dawn","album_artist":"","genre":"","duration_ms":100,"lyrics":"../secret.lrc"}]}"#,
        &[("../secret.lrc", b"pwned" as &[u8])],
    );
    fs::write(dir.path().join("secret.lrc"), "outside").unwrap();
    let err = lib.import_metadata(&slipped).unwrap_err().to_string();
    assert!(err.contains("无法读取"), "{err}");
    assert_eq!(fs::read(dir.path().join("secret.lrc")).unwrap(), b"outside");
}

#[cfg(unix)]
#[test]
fn export_replaces_or_keeps_the_previous_package_but_never_loses_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let lib = open_library(dir.path());
    let backup = dir.path().join("backup");
    fs::create_dir(&backup).unwrap();
    let package = backup.join("meta.zip");
    fs::write(&package, b"previous").unwrap();
    fs::set_permissions(&package, fs::Permissions::from_mode(0o444)).unwrap();

    lib.export_metadata(&package).unwrap();
    assert_eq!(lib.import_metadata(&package).unwrap().failed, 0);
    assert_eq!(fs::read_dir(&backup).unwrap().count(), 1, "留下了临时文件");

    let complete = fs::read(&package).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o555)).unwrap();
    // root 运行测试时目录仍然可写。
    let blocked = fs::write(backup.join("probe"), b"").is_err();
    let result = lib.export_metadata(&package);
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert!(result.is_err());
        assert_eq!(fs::read(&package).unwrap(), complete);
    }
}

#[test]
fn oversized_cover_is_skipped_without_rejecting_the_package() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    write_wav(&source_dir.join("Singer - Song.wav"), 800);
    fs::write(source_dir.join("Singer - Song.lrc"), "[00:00.00]晚上\n").unwrap();
    fs::write(
        source_dir.join("cover.jpg"),
        vec![0xFF; 20 * 1024 * 1024 + 1],
    )
    .unwrap();
    let source_lib = open_library(&dir.path().join("source-data"));
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    write_wav(&dest_dir.join("Singer - Song.wav"), 800);
    let dest_lib = open_library(&dir.path().join("dest-data"));
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!((report.filled, report.failed), (1, 0));
    let track = only_track(&dest_lib);
    assert_eq!(dest_lib.lyrics_for(track.id).unwrap().lines[0].text, "晚上");
    assert!(dest_lib.cover_bytes(track.id).unwrap().is_none());
}

fn write_manifest_zip(path: &Path, manifest: &str, files: &[(&str, &[u8])]) {
    let file = fs::File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    zip.start_file("manifest.json", options).unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}
