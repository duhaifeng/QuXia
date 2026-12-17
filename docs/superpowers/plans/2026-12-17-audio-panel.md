# 音质与音效内置页实施计划

**目标**：常用选项直接说明用途，十段均衡器默认折叠。

**实现**：沿用 Rust、egui、曲匣配色和 `Cmd::Audio`。折叠状态只存在界面，不改音频算法或存储格式。

## 页面与交互

- [x] 在 `crates/desktop/src/ui.rs` 切换设置页与歌曲列表、歌词视图；保留播放条和侧栏，区分返回原视图与切换分类。
- [x] 在 `crates/desktop/src/main.rs` 扩展 `quality_button_opens_even_at_minimum_window_size`，用实际点击检查默认隐藏预放大、展开收起不发命令、选择自定义展开、重开恢复折叠。
- [x] 运行 `cargo test --locked -p quxia-desktop quality_button`，确认旧界面不满足折叠要求。
- [x] 在 `crates/desktop/src/ui/audio.rs` 复用主题绘制总开关、六个预设和四行说明开关。把均衡器放进专业调节，独立展示输出设置，保留拖动试听、松手保存和设备刷新。
- [x] 更新 `README.md` 的音质与音效段落，复跑点击测试确认通过。

## 验收

- [x] 验证深浅色和 820×540 下的初始布局、展开滚动与长设备名。
- [x] 运行 `cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo build --release --locked` 和 `git diff --check`。全仓格式检查仅报告未改动的 `transport.rs`，单独检查本次修改的 Rust 文件通过。
