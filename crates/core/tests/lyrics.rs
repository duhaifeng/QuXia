use quxia_core::lyrics::{current_line_index, parse_lrc};

#[test]
fn parses_timed_lrc_lines() {
    let lines = parse_lrc("[00:01.00]第一句\n[00:04.50]第二句\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].time_ms, 1000);
    assert_eq!(lines[0].text, "第一句");
    assert_eq!(lines[1].time_ms, 4500);
}

#[test]
fn finds_current_line_by_position() {
    let lines = parse_lrc("[00:01.00]A\n[00:04.00]B\n[00:08.00]C\n");
    assert_eq!(current_line_index(&lines, 500), None);
    assert_eq!(current_line_index(&lines, 1000), Some(0));
    assert_eq!(current_line_index(&lines, 4500), Some(1));
    assert_eq!(current_line_index(&lines, 9000), Some(2));
}
