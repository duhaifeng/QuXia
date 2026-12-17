# QuXia

原生 Rust 本地音乐播放器。用 egui、eframe 和 Glow 绘制窗口，曲库表格只绘制可见行，不需要 Node.js、Tauri 或 WebKitGTK。

## 开发

使用稳定版 Rust。Debian / Ubuntu 开发机需要 `build-essential pkg-config libasound2-dev`。桌面需可用的 OpenGL 驱动、中文字体（推荐 `fonts-noto-cjk`）以及系统文件选择器（`xdg-desktop-portal` 和对应桌面后端）。macOS 需 Xcode Command Line Tools。

```bash
cargo test --workspace --locked
./restart.sh --release
```

## 使用

点击左侧文件夹旁的加号导入音乐。单击选中，Ctrl / Command 或 Shift 多选；双击按当前筛选和排序播放。Ctrl / Command + F 搜索，空格暂停或继续。右键歌曲编辑标签、加入播放列表、移动或删除。点击播放条右侧的音符加两行短线图标可显示或隐藏歌词；窗口宽度不足 1000 逻辑像素时自动收起。

重新打开时会恢复上次的歌曲和进度，按空格继续播放。点击搜索框左侧的准星图标可定位当前歌曲；若搜索条件挡住了歌曲，会先清空搜索，当前列表没有这首歌时再切到「全部歌曲」。

沿用旧版曲库目录（Linux `~/.local/share/quxia`，macOS `~/Library/Application Support/QuXia`）。首次使用前关闭旧进程并备份 `library.sqlite`，勿同时运行两版。自动补全会联网并写回音频标签及歌词，可在左下角关闭。

若要用副本测试，先将索引复制到单独目录，然后指定 `QUXIA_DATA_DIR=/path/to/copy QUXIA_READ_ONLY=1 cargo run --release --locked`。该模式关闭文件操作、监视和联网补全，但仍会初始化副本索引并保存本次设置。

### 音质与音效

点击播放条音量左侧的均衡器图标，歌曲列表和歌词区域会切换为「音质与音效」设置页。点击左上角「返回」或再次点击均衡器图标，回到之前的列表和歌词视图。也可以直接点击左侧的文件夹、专辑、艺人或播放列表进入对应列表。

默认使用原音和系统默认设备，自动模式优先跟随音源采样率，也可固定为 44.1、48 或 96 kHz。源与应用输出采样率不同时才进行 Sinc 重采样。页面显示的是应用实际打开的输出流，系统混音器或声卡仍可能再次转换。设备或格式不可用时会尝试回退。

点击预设卡片即可试听。开启声场拓宽、低频聚焦或低音增强也会自动启用音效。关掉「启用音效」可回到原音，保留预设和增强设置，不影响输出设备和采样率。「等响对比」尽量让音效与原音的音量接近，便于切换试听，不做整曲响度标准化。

「专业调节」每次进入设置页时默认折叠，选择「自定义」会自动展开。单独展开或收起不改变声音。调节任一频段或预放大会把当前曲线保存为自定义。「响度补偿」在曲匣音量较小时补充低音和高音，0% 关闭。所有模式都保护采样峰值，不修改音频文件。

双声道音源可单独或同时开启「声场拓宽」和「低频聚焦」，两项默认关闭。前者增强中高频的左右差异，后者让低音更集中。只想对比声场变化时，选平直的自定义均衡器、将响度补偿设为 0%，保持「启用音效」勾选，再分别切换这两项。

「低音增强」默认关闭，对所有音源生效：提升 40–90 Hz 的下潜和力度，略收 250 Hz 附近容易发闷发轰的部分，并预留 6 dB 余量减少限幅，所以开启后整体音量会略低。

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
