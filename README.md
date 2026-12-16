# QuXia

本地音乐播放器。界面接近 foobar：左侧曲库、中间歌曲表、底部播放条、右侧歌词。

## 开发

Linux 需要 WebKitGTK 4.1 开发包和 ALSA 头文件。然后：

```bash
npm install
npm run tauri dev
```

## 打包

```bash
npm run tauri build
```

Linux 产物在 `src-tauri/target/release/bundle/deb/`。macOS 需在 Mac 上构建 `.app` / `.dmg`。

## 能力

- 监视并扫描本地文件夹
- 文件夹 / 专辑 / 艺人 / 播放列表
- FLAC、MP3、AAC/M4A、ALAC、WAV、AIFF、OGG、Opus；CUE 分轨；APE/WavPack 视解码器而定
- 标签写回文件，支持重命名、移动、删除
- 歌词：同名 `.lrc`、内嵌，没有再向 LRCLIB 和酷狗查找
- 元数据：本地优先，再 MusicBrainz / Cover Art Archive，再酷狗
