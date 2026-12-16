use quxia_core::library::Library;
use quxia_core::types::TrackQuery;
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
