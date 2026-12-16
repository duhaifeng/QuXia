# QuXia

原生 Rust 本地音乐播放器。用 egui、eframe 和 Glow 绘制窗口，曲库表格只绘制可见行，不需要 Node.js、Tauri 或 WebKitGTK。

## 开发

使用稳定版 Rust。Debian / Ubuntu 开发机需要 `build-essential pkg-config libasound2-dev`。桌面需可用的 OpenGL 驱动、中文字体（推荐 `fonts-noto-cjk`）以及系统文件选择器（`xdg-desktop-portal` 和对应桌面后端）。macOS 需 Xcode Command Line Tools。

```bash
cargo test --workspace --locked
./restart.sh --release
```

## 使用

点击左侧文件夹旁的加号导入音乐。单击选中，Ctrl / Command 或 Shift 多选；双击按当前筛选和排序播放。Ctrl / Command + F 搜索，空格暂停或继续。右键歌曲编辑标签、加入播放列表、移动或删除。播放条右侧的麦克风图标显示或隐藏歌词；窗口宽度不足 1000 逻辑像素时自动收起。

沿用旧版曲库目录（Linux `~/.local/share/quxia`，macOS `~/Library/Application Support/QuXia`）。首次使用前关闭旧进程并备份 `library.sqlite`，勿同时运行两版。自动补全会联网并写回音频标签及歌词，可在左下角关闭。

若要用副本测试，先将索引复制到单独目录，然后指定 `QUXIA_DATA_DIR=/path/to/copy QUXIA_READ_ONLY=1 cargo run --release --locked`。该模式关闭文件操作、监视和联网补全，但仍会初始化副本索引并保存本次设置。

## 打包

```bash
./package-deb.sh  # Linux amd64 的 .deb；其他系统需 Docker
./package-mac.sh  # macOS，生成本机架构的 app 和 zip
```

产物在 `dist/`。Debian 包名 `qu-xia`，命令 `quxia`，系统依赖由构建环境决定。macOS 脚本仅使用本机临时签名，不包含公证。旧入口 `packaging/linux.sh`、`packaging/macos.sh` 仍可用，产物在 `target/release/bundle/native/`。

## 能力

- 监视并扫描本地文件夹
- 文件夹 / 专辑 / 艺人 / 播放列表
- FLAC、MP3、AAC/M4A、ALAC、WAV、AIFF、OGG、Opus；CUE 分轨；APE/WavPack 视解码器而定
- 标签写回文件，支持重命名、移动、删除
- 歌词：同名 `.lrc`、内嵌，没有再向 LRCLIB 和酷狗查找
- 元数据：本地优先，再 MusicBrainz / Cover Art Archive，再酷狗
