use quxia_core::library::Library;
use quxia_core::scan::scan_root;
use quxia_core::tags::{read_tags, write_tags};
use quxia_core::types::TrackQuery;
use quxia_core::TagEdit;
use std::fs;
use std::io::Read;
use std::path::Path;
use tempfile::tempdir;

fn mpeg_frame() -> Vec<u8> {
    let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
    frame.resize(417, 0);
    frame
}

fn write_mp3(path: &Path, tag: &[u8]) {
    let mut bytes = tag.to_vec();
    let frame = mpeg_frame();
    for _ in 0..4 {
        bytes.extend_from_slice(&frame);
    }
    fs::write(path, bytes).unwrap();
}

fn id3v2_frame(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::from(*id);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(payload);
    frame
}

fn id3v2(frames: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = frames.iter().flatten().copied().collect();
    let size = body.len();
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&[
        ((size >> 21) & 0x7f) as u8,
        ((size >> 14) & 0x7f) as u8,
        ((size >> 7) & 0x7f) as u8,
        (size & 0x7f) as u8,
    ]);
    tag.extend(body);
    tag
}

fn text_frame(id: &[u8; 4], encoding: u8, raw: &[u8]) -> Vec<u8> {
    let mut payload = vec![encoding];
    payload.extend_from_slice(raw);
    id3v2_frame(id, &payload)
}

fn id3v1(title: &[u8], artist: &[u8], album: &[u8]) -> Vec<u8> {
    let mut tag = b"TAG".to_vec();
    for field in [title, artist, album] {
        let mut slot = [0u8; 30];
        slot[..field.len().min(30)].copy_from_slice(&field[..field.len().min(30)]);
        tag.extend_from_slice(&slot);
    }
    tag.extend_from_slice(&[0u8; 35]);
    tag
}

#[test]
fn reads_gbk_bytes_marked_as_latin1() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("gbk.mp3");
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 0, b"\xbc\xc5\xbe\xb2\xc9\xbd\xc1\xd6\x00"),
            text_frame(b"TPE1", 0, b"\xb0\xe0\xb5\xc3\xc8\xf0\x00"),
            text_frame(b"TALB", 0, b"\xd0\xa1\xc2\xb7\x00"),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("寂静山林"));
    assert_eq!(tags.artist.as_deref(), Some("班得瑞"));
    assert_eq!(tags.album.as_deref(), Some("小路"));
}

#[test]
fn reads_short_gbk_titles_marked_as_latin1() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("short-gbk.mp3");
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 0, b"\xc2\xe8\xc2\xe8\xb5\xc4\xce\xc7\x00"),
            text_frame(b"TPE1", 0, b"\xb9\xa8\xabh\x00"),
            text_frame(b"TALB", 0, b"70\xc1\xb5\xb8\xe8\x00"),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("妈妈的吻"));
    assert_eq!(tags.artist.as_deref(), Some("龚玥"));
    assert_eq!(tags.album.as_deref(), Some("70恋歌"));
}

#[test]
fn reads_gbk_album_with_ascii_suffix() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("suffix.mp3");
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 0, b"\xb6\xc1\xc4\xe3\x00"),
            text_frame(b"TPE1", 0, b"\xb7\xd1\xcf\xe8\x00"),
            text_frame(b"TALB", 0, b"NOW\xcf\xd6\xd4\xda\x00"),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("读你"));
    assert_eq!(tags.artist.as_deref(), Some("费翔"));
    assert_eq!(tags.album.as_deref(), Some("NOW现在"));
}

#[test]
fn reads_utf8_bytes_marked_as_latin1() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("utf8.mp3");
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(
                b"TIT2",
                0,
                b"\xe7\xad\x89\xe4\xbd\xa0\xe7\x88\xb1\xe6\x88\x91\x00",
            ),
            text_frame(b"TPE1", 0, b"\xe9\x99\x88\xe6\x98\x8e\x00"),
            text_frame(
                b"TALB",
                0,
                b"\xe5\xbf\xab\xe4\xb9\x90\xe8\x80\x81\xe5\xae\xb6\x00",
            ),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("等你爱我"));
    assert_eq!(tags.artist.as_deref(), Some("陈明"));
    assert_eq!(tags.album.as_deref(), Some("快乐老家"));
}

#[test]
fn reads_gbk_id3v1_tags() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("v1.mp3");
    let frame = mpeg_frame();
    let mut bytes = Vec::new();
    for _ in 0..4 {
        bytes.extend_from_slice(&frame);
    }
    bytes.extend(id3v1(
        b"\xbc\xc5\xbe\xb2\xc9\xbd\xc1\xd6",
        b"\xb0\xe0\xb5\xc3\xc8\xf0",
        b"\xbc\xc5\xbe\xb2\xc9\xbd\xc1\xd6",
    ));
    fs::write(&path, bytes).unwrap();

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("寂静山林"));
    assert_eq!(tags.artist.as_deref(), Some("班得瑞"));
    assert_eq!(tags.album.as_deref(), Some("寂静山林"));
}

#[test]
fn keeps_correct_unicode_and_western_latin1() {
    let dir = tempdir().unwrap();
    let utf8 = dir.path().join("ok.mp3");
    write_mp3(
        &utf8,
        &id3v2(&[
            text_frame(b"TIT2", 3, "自作多情".as_bytes()),
            text_frame(b"TPE1", 3, "周慧敏".as_bytes()),
        ]),
    );
    let tags = read_tags(&utf8).unwrap();
    assert_eq!(tags.title.as_deref(), Some("自作多情"));
    assert_eq!(tags.artist.as_deref(), Some("周慧敏"));

    let west = dir.path().join("west.mp3");
    write_mp3(
        &west,
        &id3v2(&[
            text_frame(b"TIT2", 0, b"Halo\x00"),
            text_frame(b"TPE1", 0, b"Beyonc\xe9\x00"),
            text_frame(b"TALB", 0, b"C\xe9line Dion\x00"),
        ]),
    );
    let tags = read_tags(&west).unwrap();
    assert_eq!(tags.title.as_deref(), Some("Halo"));
    assert_eq!(tags.artist.as_deref(), Some("Beyoncé"));
    assert_eq!(tags.album.as_deref(), Some("Céline Dion"));
}

#[test]
fn reads_utf16_payload_marked_as_latin1() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("utf16.mp3");
    // UTF-16 LE BOM + 草原上升起不落的太阳
    let title = b"\xff\xfeI\x83\x9fS\nNGSw\x8d\rN=\x84\x84v*Y3\x96";
    let artist = b"\xff\xfeM\x96.YSS\x9bs";
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 0, title),
            text_frame(b"TPE1", 0, artist),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("草原上升起不落的太阳"));
    assert_eq!(tags.artist.as_deref(), Some("降央卓玛"));
}

#[test]
fn scan_falls_back_when_title_tag_is_unusable() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    write_mp3(
        &music.join("降央卓玛 - 草原上升起不落的太阳.mp3"),
        &id3v2(&[text_frame(b"TIT2", 0, b"\xff?")]),
    );

    let tracks = scan_root(&music).unwrap();
    assert_eq!(tracks[0].title, "草原上升起不落的太阳");
    assert_eq!(tracks[0].artist, "降央卓玛");
}

#[test]
fn scan_uses_repaired_tag_text() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    write_mp3(
        &music.join("track.mp3"),
        &id3v2(&[
            text_frame(b"TIT2", 0, b"\xbc\xc5\xbe\xb2\xc9\xbd\xc1\xd6\x00"),
            text_frame(b"TPE1", 0, b"\xb0\xe0\xb5\xc3\xc8\xf0\x00"),
        ]),
    );

    let tracks = scan_root(&music).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "寂静山林");
    assert_eq!(tracks[0].artist, "班得瑞");
}

#[test]
fn writing_tags_leaves_the_open_playback_file_unchanged() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("playing.mp3");
    write_mp3(
        &path,
        &id3v2(&[text_frame(b"TIT2", 3, "旧标题".as_bytes())]),
    );
    let original = fs::read(&path).unwrap();
    let mut playing = fs::File::open(&path).unwrap();

    write_tags(
        &path,
        &TagEdit {
            title: Some("新标题".into()),
            artist: None,
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
        },
    )
    .unwrap();

    let mut heard = Vec::new();
    playing.read_to_end(&mut heard).unwrap();
    assert_eq!(heard, original, "播放中的文件被原地改写，解码会闪断");
    assert_eq!(read_tags(&path).unwrap().title.as_deref(), Some("新标题"));
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains("quxia-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "写完后还留着临时文件：{leftovers:?}");
}

#[test]
fn writing_tags_through_a_symlink_updates_the_target() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("real.mp3");
    write_mp3(
        &target,
        &id3v2(&[text_frame(b"TIT2", 3, "旧标题".as_bytes())]),
    );
    let link = dir.path().join("link.mp3");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let original = fs::read(&target).unwrap();
    let mut playing = fs::File::open(&link).unwrap();

    write_tags(
        &link,
        &TagEdit {
            title: Some("新标题".into()),
            artist: None,
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
        },
    )
    .unwrap();

    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    let mut heard = Vec::new();
    playing.read_to_end(&mut heard).unwrap();
    assert_eq!(heard, original, "播放中的目标文件被原地改写");
    assert_eq!(read_tags(&target).unwrap().title.as_deref(), Some("新标题"));
}

#[test]
fn reads_other_tags_when_the_date_is_not_digits() {
    for date in [b"2020/01/01\0".as_slice(), b"2020.01.01\0".as_slice()] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("dated.mp3");
        write_mp3(
            &path,
            &id3v2(&[
                text_frame(b"TIT2", 3, b"Song\0"),
                text_frame(b"TPE1", 3, b"Singer\0"),
                text_frame(b"TDRC", 0, date),
            ]),
        );

        let tags = read_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.artist.as_deref(), Some("Singer"));
        assert!(tags.duration_ms > 0, "坏日期不应把时长读成 0");

        write_tags(
            &path,
            &TagEdit {
                title: None,
                artist: None,
                album: Some("Dawn".into()),
                album_artist: None,
                track_number: None,
                disc_number: None,
                year: None,
                genre: None,
            },
        )
        .unwrap();
        let tags = read_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.album.as_deref(), Some("Dawn"));
        assert!(tags.duration_ms > 0);
    }
}

#[test]
fn reads_lyrics_when_utf16_content_has_no_bom() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("lyrics.mp3");
    let uslt = [
        1, b'e', b'n', b'g', 0xFF, 0xFE, 0x00, 0x00, 0x5A, 0x66, 0x0A, 0x4E,
    ];
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            id3v2_frame(b"USLT", &uslt),
            text_frame(b"TIT3", 1, &[0x81]),
        ]),
    );

    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("Song"));
    assert_eq!(tags.artist.as_deref(), Some("Singer"));
    assert_eq!(tags.lyrics.as_deref(), Some("晚上"));

    let mut title = vec![1];
    for byte in b"Song" {
        title.push(*byte);
        title.push(0);
    }
    let named = dir.path().join("title.mp3");
    write_mp3(&named, &id3v2(&[id3v2_frame(b"TIT2", &title)]));
    assert_eq!(read_tags(&named).unwrap().title.as_deref(), Some("Song"));

    let bare = dir.path().join("bare-desc.mp3");
    write_mp3(
        &bare,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            id3v2_frame(
                b"USLT",
                &[1, b'e', b'n', b'g', 0x00, 0x00, 0x5A, 0x66, 0x0A, 0x4E],
            ),
        ]),
    );
    assert_eq!(read_tags(&bare).unwrap().lyrics.as_deref(), Some("晚上"));
}

#[test]
fn reads_other_tags_when_utf8_text_is_invalid() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad-utf8.mp3");
    write_mp3(
        &path,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TIT3", 3, &[0xB8, 0xE8, 0xC7, 0xFA]),
            id3v2_frame(b"USLT", &[3, b'e', b'n', b'g', 0x00, 0xB8, 0xE8]),
        ]),
    );
    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.title.as_deref(), Some("Song"));
    assert_eq!(tags.artist.as_deref(), Some("Singer"));
    assert!(tags.lyrics.is_none());

    let broken = dir.path().join("broken-title.mp3");
    write_mp3(
        &broken,
        &id3v2(&[
            text_frame(b"TIT2", 3, &[0xB8, 0xE8, 0xC7, 0xFA]),
            text_frame(b"TPE1", 3, b"Singer\0"),
        ]),
    );
    let tags = read_tags(&broken).unwrap();
    assert!(tags.title.is_none());
    assert_eq!(tags.artist.as_deref(), Some("Singer"));
}

#[test]
fn import_fills_song_whose_date_is_not_digits() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.mp3");
    write_mp3(
        &source,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TALB", 3, b"Dawn\0"),
        ]),
    );
    fs::write(source.with_extension("lrc"), "[00:01.00]晚上\n").unwrap();
    let source_lib = Library::open(dir.path().join("source-data")).unwrap();
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.mp3");
    write_mp3(
        &dest,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TDRC", 0, b"2020/01/01\0"),
        ]),
    );
    let dest_lib = Library::open(dir.path().join("dest-data")).unwrap();
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.failed, 0, "{:?}", report.first_error);
    assert_eq!(report.filled, 1);
    let track = dest_lib
        .query_tracks(&TrackQuery::default())
        .unwrap()
        .remove(0);
    assert_eq!(track.album, "Dawn");
    assert_eq!(read_tags(&dest).unwrap().album.as_deref(), Some("Dawn"));
    assert_eq!(dest_lib.lyrics_for(track.id).unwrap().lines[0].text, "晚上");
}

#[test]
fn import_fills_song_whose_utf16_lyrics_have_no_bom() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.mp3");
    write_mp3(
        &source,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TALB", 3, b"Dawn\0"),
        ]),
    );
    let source_lib = Library::open(dir.path().join("source-data")).unwrap();
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.mp3");
    write_mp3(
        &dest,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            id3v2_frame(
                b"USLT",
                &[1, b'e', b'n', b'g', 0xFF, 0xFE, 0x00, 0x00, 0x5A, 0x66],
            ),
        ]),
    );
    let dest_lib = Library::open(dir.path().join("dest-data")).unwrap();
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.failed, 0, "{:?}", report.first_error);
    assert_eq!(report.filled, 1);
    assert_eq!(read_tags(&dest).unwrap().album.as_deref(), Some("Dawn"));
}

#[test]
fn import_fills_song_whose_utf8_text_is_invalid() {
    let dir = tempdir().unwrap();
    let source_dir = dir.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("Singer - Song.mp3");
    write_mp3(
        &source,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TALB", 3, b"Dawn\0"),
        ]),
    );
    let source_lib = Library::open(dir.path().join("source-data")).unwrap();
    source_lib.add_root(source_dir.to_str().unwrap()).unwrap();
    let package = dir.path().join("meta.zip");
    source_lib.export_metadata(&package).unwrap();

    let dest_dir = dir.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let dest = dest_dir.join("copy.mp3");
    write_mp3(
        &dest,
        &id3v2(&[
            text_frame(b"TIT2", 3, b"Song\0"),
            text_frame(b"TPE1", 3, b"Singer\0"),
            text_frame(b"TALB", 3, &[0xB8, 0xE8, 0xC7, 0xFA]),
        ]),
    );
    let dest_lib = Library::open(dir.path().join("dest-data")).unwrap();
    dest_lib.add_root(dest_dir.to_str().unwrap()).unwrap();
    let report = dest_lib.import_metadata(&package).unwrap();
    assert_eq!(report.failed, 0, "{:?}", report.first_error);
    assert_eq!(report.filled, 1);
    assert_eq!(read_tags(&dest).unwrap().album.as_deref(), Some("Dawn"));
}

#[test]
fn reads_gbk_cue_and_lrc() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    write_mp3(&music.join("album.mp3"), &[]);
    fs::write(
        music.join("album.cue"),
        [
            b"TITLE \"".as_slice(),
            b"\xbc\xc5\xbe\xb2\xc9\xbd\xc1\xd6",
            b"\"\nFILE \"album.mp3\" WAVE\nTRACK 01 AUDIO\nTITLE \"",
            b"\xd2\xbb",
            b"\"\nINDEX 01 00:00:00\n",
        ]
        .concat(),
    )
    .unwrap();
    fs::write(music.join("song.mp3"), mpeg_frame().repeat(4)).unwrap();
    fs::write(
        music.join("song.lrc"),
        b"[00:00.00]\xb5\xda\xd2\xbb\xbe\xe4\n",
    )
    .unwrap();

    let tracks = scan_root(&music).unwrap();
    let cue = tracks
        .iter()
        .find(|track| track.cue_index == Some(1))
        .expect("gbk cue");
    assert_eq!(cue.album, "寂静山林");
    assert_eq!(cue.title, "一");

    let library = quxia_core::Library::open(dir.path().join("data")).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let song = library
        .query_tracks(&quxia_core::TrackQuery::default())
        .unwrap()
        .into_iter()
        .find(|track| track.file_name == "song.mp3")
        .unwrap();
    let lyrics = library.lyrics_for(song.id).unwrap();
    assert_eq!(lyrics.lines[0].text, "第一句");
}
