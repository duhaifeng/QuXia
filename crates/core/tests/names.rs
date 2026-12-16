use quxia_core::names::guess_from_filename;

#[test]
fn guesses_artist_and_title_from_dash_name() {
    let guess = guess_from_filename("周杰伦 - 晴天.flac");
    assert_eq!(guess.artist.as_deref(), Some("周杰伦"));
    assert_eq!(guess.title.as_deref(), Some("晴天"));
    assert_eq!(guess.track_number, None);
}

#[test]
fn guesses_track_number_and_title() {
    let guess = guess_from_filename("01. 晴天.flac");
    assert_eq!(guess.track_number, Some(1));
    assert_eq!(guess.title.as_deref(), Some("晴天"));
}

#[test]
fn uses_stem_when_pattern_is_unknown() {
    let guess = guess_from_filename("demo.wav");
    assert_eq!(guess.title.as_deref(), Some("demo"));
}
