use quxia_core::enrich::{accept_match, fill_missing, MatchCandidate, TrackFacts};

#[test]
fn accepts_same_title_artist_and_close_duration() {
    let local = TrackFacts {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: None,
        duration_ms: Some(269_000),
    };
    let candidate = MatchCandidate {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: Some("叶惠美".into()),
        duration_ms: Some(270_000),
        cover_url: None,
        lyrics: None,
    };
    assert!(accept_match(&local, &candidate));
}

#[test]
fn rejects_duration_too_far() {
    let local = TrackFacts {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: None,
        duration_ms: Some(269_000),
    };
    let candidate = MatchCandidate {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: None,
        duration_ms: Some(280_000),
        cover_url: None,
        lyrics: None,
    };
    assert!(!accept_match(&local, &candidate));
}

#[test]
fn fills_only_missing_fields() {
    let mut local = TrackFacts {
        title: "晴天".into(),
        artist: String::new(),
        album: None,
        duration_ms: Some(269_000),
    };
    let candidate = MatchCandidate {
        title: "别的名字".into(),
        artist: "周杰伦".into(),
        album: Some("叶惠美".into()),
        duration_ms: Some(269_000),
        cover_url: None,
        lyrics: None,
    };
    fill_missing(&mut local, &candidate);
    assert_eq!(local.title, "晴天");
    assert_eq!(local.artist, "周杰伦");
    assert_eq!(local.album.as_deref(), Some("叶惠美"));
}
