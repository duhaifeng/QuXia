# QuXia 原生桌面迁移 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在保留原用户数据的前提下，用原生桌面程序替换 WebView。

**Architecture:** `quxia-core` 保留曲库、播放和文件能力。桌面程序后台线程持有曲库，主线程通过消息发送命令及消费结果，只绘制可见行。

**Tech Stack:** Rust、eframe 0.33、Glow、SQLite、rodio、Linux dpkg、macOS hdiutil。

## Global Constraints

按 [设计稿](../specs/2026-12-16-native-egui-design.md) 的尺寸、色值和验收指标执行；用户文件只读测试，写入只用临时夹具。仅旧版推送至 main。原型和完整迁移均在 native-egui 分支验证。

### 1. 曲库与播放边界

- [x] 在 `crates/core/tests/library.rs` 用临时 WAV 测试重扫后列表关联不变、重扫后旧请求被拒绝、起播曲目消失时不会误播第一首。
- [x] `crates/core/src/db.rs` 按路径和 CUE 编号保留稳定 ID，`crates/core/src/library.rs` 应用补全前核对当前曲目，桌面端根据播放状态反馈起播失败。
- [x] `crates/desktop/src/worker.rs` 中用 `std::sync::mpsc` 接收曲库和播放命令；独立扫描和查询网络，按歌曲归属提交结果，使用 `egui::Context::request_repaint` 唤醒窗口。

### 2. 只读原型

- [x] 在 `Cargo.toml` 加入 `crates/desktop`；`crates/desktop/Cargo.toml` 关闭 eframe 默认特性，选择 `glow,default_fonts,x11,wayland`。在 `crates/desktop/src/main.rs` 对搜索、排序、选中和播放状态做回归测试。
- [x] `crates/desktop/src/ui.rs` 组合导航、搜索、歌词、播放区，`crates/desktop/src/theme.rs` 负责颜色、图标与系统中文字体。使用 `ScrollArea::show_rows` 保持十万曲目只绘制视口附近的行。
- [x] `cargo build --release -p quxia-desktop`。用同一份 6479 首索引副本和 MP3、Xvfb 软件 OpenGL、虚拟声卡测量。旧 Tauri 发布版与原生原型的首屏内容分别约 1933 / 195 ms（不是可交互耗时），进程树 PSS 空闲约 418 / 121 MiB，播放约 511 / 128 MiB。空闲未达到 100 MiB；软件渲染环境的测量不能代替实机 GPU 数据。

### 3. 完整交互与发布

- [x] 在 `crates/desktop/src/dialogs.rs` 将旧版文本指令替换成中文菜单和表单，接入文件选择、标签、重命名、移动、确认删除、列表与后台补全。用临时文件测试取消及写回。
- [x] 在 `packaging/` 实现 Linux `.deb` 和 macOS `.app`/`.dmg`，用 `dpkg-deb --info` 和 `ldd` 检查 Linux 依赖与包名，使用 `apt-get -s` 模拟安装。
- [x] 替换旧入口，清理 Web 依赖，更新 `README.md` 和 `docs/design.md`。执行 `cargo test --workspace --locked`、`cargo build --release --locked` 和桌面回归。
- [ ] 在安装了旧版的 Linux 桌面上验证实际升级；在 Mac 上验证构建、输入法、快捷键和音频输出。本机仅验证 macOS 脚本语法。
