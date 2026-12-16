use quxia_core::scan::scan_root;
use quxia_core::tags::read_tags;
use std::fs;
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
