use quxia_core::tags::{read_tags, write_rating};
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

fn text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut payload = vec![3];
    payload.extend(text.as_bytes());
    id3v2_frame(id, &payload)
}

fn popm(rating: u8) -> Vec<u8> {
    id3v2_frame(b"POPM", &[0, rating, 0, 0, 0, 0])
}

#[test]
fn popm_bytes_map_to_stars() {
    let dir = tempdir().unwrap();
    let loved = dir.path().join("loved.mp3");
    write_mp3(&loved, &id3v2(&[popm(255)]));
    let tags = read_tags(&loved).unwrap();
    assert!(tags.stars_from_file);
    assert_eq!(tags.stars, 5);

    let four = dir.path().join("four.mp3");
    write_mp3(&four, &id3v2(&[popm(196)]));
    assert_eq!(read_tags(&four).unwrap().stars, 4);

    let one = dir.path().join("one.mp3");
    write_mp3(&one, &id3v2(&[popm(1)]));
    assert_eq!(read_tags(&one).unwrap().stars, 1);
}

#[test]
fn liking_writes_popm_and_keeps_the_title() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.mp3");
    write_mp3(&path, &id3v2(&[text_frame(b"TIT2", "原标题")]));
    write_rating(&path, true).unwrap();
    let tags = read_tags(&path).unwrap();
    assert_eq!(tags.stars, 5);
    assert_eq!(tags.title.as_deref(), Some("原标题"));

    write_rating(&path, false).unwrap();
    assert_eq!(read_tags(&path).unwrap().stars, 0);
    assert_eq!(read_tags(&path).unwrap().title.as_deref(), Some("原标题"));
}

#[test]
fn clearing_a_four_star_rating_removes_it_from_the_file() {
    let dir = tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    let path = music.join("four.mp3");
    write_mp3(&path, &id3v2(&[text_frame(b"TIT2", "四星"), popm(196)]));
    let library = quxia_core::Library::open(dir.path().join("data")).unwrap();
    library.add_root(music.to_str().unwrap()).unwrap();
    let track = library
        .query_tracks(&quxia_core::TrackQuery::default())
        .unwrap()
        .remove(0);
    assert_eq!(track.stars, 4);
    library.set_liked(track.id, false).unwrap();
    assert_eq!(read_tags(&path).unwrap().stars, 0);
    assert_eq!(read_tags(&path).unwrap().title.as_deref(), Some("四星"));
    assert_eq!(library.track(track.id).unwrap().unwrap().stars, 0);
}
