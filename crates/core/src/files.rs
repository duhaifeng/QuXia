use crate::error::{Error, Result};
use crate::tags::{read_tags, temp_beside, write_tags};
use crate::types::{FileVersion, TagEdit, Track};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

impl FileVersion {
    pub(crate) fn read(path: &str) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            #[cfg(unix)]
            node: (meta.dev(), meta.ino()),
            #[cfg(unix)]
            origin: read_origin(Path::new(path), (meta.dev(), meta.ino())),
            created: meta.created().ok(),
            modified: meta.modified().ok()?,
            len: meta.len(),
        })
    }

    /// 改名之前记下这首文件的身份。改名会换成新 inode，调用方再 `remember`。
    pub(crate) fn predecessor(path: &Path) -> Option<(u64, u64)> {
        #[cfg(unix)]
        {
            let node = node_of(path)?;
            Some(read_origin(path, node).unwrap_or(node))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }

    /// 把 `origin` 记到换过 inode 的文件旁边。旁路文件里的 inode 必须和现在的文件一致才算数。
    pub(crate) fn remember(path: &Path, origin: (u64, u64)) {
        #[cfg(unix)]
        {
            let Some(node) = node_of(path) else {
                return;
            };
            let Some(dest) = identity_path(path) else {
                return;
            };
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&node.0.to_le_bytes());
            bytes[8..16].copy_from_slice(&node.1.to_le_bytes());
            bytes[16..24].copy_from_slice(&origin.0.to_le_bytes());
            bytes[24..].copy_from_slice(&origin.1.to_le_bytes());
            let _ = fs::write(dest, bytes);
        }
        #[cfg(not(unix))]
        {
            let _ = (path, origin);
        }
    }

    pub(crate) fn same_file(self, other: Self) -> bool {
        #[cfg(unix)]
        {
            if self.node == other.node {
                return self.created == other.created;
            }
            // 自己改标签换过 inode，或两次改写都从同一首接过来。
            return self.origin == Some(other.node)
                || (self.origin.is_some() && self.origin == other.origin);
        }
        #[cfg(not(unix))]
        {
            self.created == other.created
        }
    }
}

#[cfg(unix)]
fn node_of(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.dev(), meta.ino()))
}

#[cfg(unix)]
fn read_origin(path: &Path, node: (u64, u64)) -> Option<(u64, u64)> {
    let bytes = fs::read(identity_path(path)?).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let current = (
        u64::from_le_bytes(bytes[..8].try_into().ok()?),
        u64::from_le_bytes(bytes[8..16].try_into().ok()?),
    );
    if current != node {
        return None;
    }
    Some((
        u64::from_le_bytes(bytes[16..24].try_into().ok()?),
        u64::from_le_bytes(bytes[24..].try_into().ok()?),
    ))
}

fn identity_path(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let mut hidden = std::ffi::OsString::from(".");
    hidden.push(name);
    hidden.push(".quxia-id");
    Some(path.with_file_name(hidden))
}

fn move_identity(from: &Path, to: &Path) {
    let (Some(src), Some(dest)) = (identity_path(from), identity_path(to)) else {
        return;
    };
    // 跨盘后文件换了 inode，旧记录不再有效，删掉即可。
    if src.is_file() && !dest.exists() && fs::rename(&src, dest).is_err() {
        let _ = fs::remove_file(src);
    }
}

fn remove_identity(path: &Path) {
    if let Some(src) = identity_path(path) {
        let _ = fs::remove_file(src);
    }
}

pub fn apply_tags(track: &Track, edit: &TagEdit) -> Result<()> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨请改 CUE 文件，第一版不写回整轨标签"));
    }
    write_tags(Path::new(&track.path), edit)
}

pub fn rename_track(track: &Track, new_file_name: &str) -> Result<PathBuf> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独重命名音频文件"));
    }
    let new_file_name = new_file_name.trim();
    if new_file_name.is_empty() || new_file_name.contains('/') || new_file_name.contains('\\') {
        return Err(Error::msg("文件名无效"));
    }
    let src = PathBuf::from(&track.path);
    let dest = src
        .parent()
        .ok_or_else(|| Error::msg("找不到文件目录"))?
        .join(new_file_name);
    if dest.exists() {
        return Err(Error::msg("目标文件已存在"));
    }
    fs::rename(&src, &dest)?;
    rename_sidecar(&src, &dest);
    move_identity(&src, &dest);
    Ok(dest)
}

pub fn move_track(track: &Track, dest_dir: &Path) -> Result<PathBuf> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独移动音频文件"));
    }
    if !dest_dir.is_dir() {
        return Err(Error::msg("目标文件夹不存在"));
    }
    let src = PathBuf::from(&track.path);
    let dest = dest_dir.join(src.file_name().ok_or_else(|| Error::msg("文件名无效"))?);
    if dest.exists() {
        return Err(Error::msg("目标位置已有同名文件"));
    }
    relocate(&src, &dest)?;
    rename_sidecar(&src, &dest);
    move_identity(&src, &dest);
    Ok(dest)
}

// 同盘直接改名。跨盘先在目标目录写完临时文件再改名，最后才删原文件，中途失败时原文件不动。
fn relocate(src: &Path, dest: &Path) -> Result<()> {
    match fs::rename(src, dest) {
        Err(err) if err.kind() == ErrorKind::CrossesDevices => {}
        renamed => return Ok(renamed?),
    }
    // 临时文件名由 crates/core/src/tags.rs 生成，扫描不会把它当成音频。
    let tmp = temp_beside(dest)?;
    let copied = (|| -> Result<()> {
        let mut input = fs::File::open(src)?;
        let meta = input.metadata()?;
        let mut output = fs::File::create_new(&tmp)?;
        if io::copy(&mut input, &mut output)? != meta.len() {
            return Err(Error::msg("复制不完整，原文件未移动"));
        }
        // FAT、exFAT 等不支持 Unix 权限，保留不了也不影响移动。
        let _ = output.set_permissions(meta.permissions());
        let _ = meta.modified().and_then(|time| output.set_modified(time));
        output.sync_all()?;
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if let Err(err) = copied {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::remove_file(src) {
        let _ = fs::remove_file(dest);
        return Err(err.into());
    }
    Ok(())
}

pub fn delete_track_file(track: &Track) -> Result<()> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独删除整轨文件"));
    }
    let path = Path::new(&track.path);
    if path.exists() {
        fs::remove_file(path)?;
    }
    remove_identity(path);
    for sidecar in crate::lyrics::sidecar_candidates(path) {
        if sidecar.exists() {
            let _ = fs::remove_file(sidecar);
        }
    }
    Ok(())
}

pub fn suggested_file_name(track: &Track) -> String {
    let ext = Path::new(&track.path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("flac");
    let artist = sanitize(&track.artist);
    let title = sanitize(&track.title);
    if artist.is_empty() {
        format!("{title}.{ext}")
    } else {
        format!("{artist} - {title}.{ext}")
    }
}

pub fn refresh_track_from_disk(track: &mut Track) -> Result<()> {
    let tags = read_tags(Path::new(&track.path))?;
    if let Some(title) = tags.title.filter(|v| !v.trim().is_empty()) {
        track.title = title;
    }
    if let Some(artist) = tags.artist.filter(|v| !v.trim().is_empty()) {
        track.artist = artist;
    }
    if let Some(album) = tags.album {
        track.album = album;
    }
    track.album_artist = tags.album_artist.unwrap_or_default();
    track.track_number = tags.track_number.or(track.track_number);
    track.disc_number = tags.disc_number.or(track.disc_number);
    track.year = tags.year.or(track.year);
    if let Some(genre) = tags.genre {
        track.genre = genre;
    }
    track.has_cover = tags.cover.is_some() || track.has_cover;
    track.file_name = Path::new(&track.path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&track.file_name)
        .to_string();
    track.folder = Path::new(&track.path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(())
}

fn rename_sidecar(old_audio: &Path, new_audio: &Path) {
    let old_sides = crate::lyrics::sidecar_candidates(old_audio);
    let new_sides = crate::lyrics::sidecar_candidates(new_audio);
    for (from, to) in old_sides.into_iter().zip(new_sides) {
        if from.is_file() && !to.exists() {
            let _ = relocate(&from, &to);
        }
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => ch,
        })
        .collect::<String>()
        .trim()
        .to_string()
}
