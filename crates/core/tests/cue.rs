use quxia_core::cue::parse_cue;

#[test]
fn parses_two_tracks_with_offsets() {
    let text = r#"
PERFORMER "Album Artist"
TITLE "Album"
FILE "album.flac" WAVE
  TRACK 01 AUDIO
    TITLE "One"
    PERFORMER "Singer"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Two"
    INDEX 01 03:10:00
"#;
    let sheet = parse_cue(text).expect("cue");
    assert_eq!(sheet.file_name, "album.flac");
    assert_eq!(sheet.album.as_deref(), Some("Album"));
    assert_eq!(sheet.tracks.len(), 2);
    assert_eq!(sheet.tracks[0].title.as_deref(), Some("One"));
    assert_eq!(sheet.tracks[0].start_ms, 0);
    assert_eq!(sheet.tracks[1].start_ms, 190_000);
    assert_eq!(sheet.tracks[0].end_ms, Some(190_000));
    assert_eq!(sheet.tracks[1].end_ms, None);
}

#[test]
fn rejects_cue_without_file() {
    let err = parse_cue("TRACK 01 AUDIO\nINDEX 01 00:00:00\n").unwrap_err();
    assert!(err.to_string().contains("FILE"));
}
