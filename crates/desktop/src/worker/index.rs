use super::*;
use std::path::Path;

// 写文件、重扫和提交补全串行执行，使用索引线程自己的 Library，不占用播放控制。
pub(super) fn start(
    inbox: Receiver<Job>,
    lib: Library,
    links: Links,
    watch: Option<Sender<Vec<String>>>,
) {
    thread::spawn(move || {
        let Links {
            shared,
            events,
            media,
            ..
        } = &links;
        let mut watched = Vec::new();
        for job in std::iter::once(Job::Command(Cmd::Reload)).chain(inbox) {
            if matches!(job, Job::Quit) {
                break;
            }
            let refresh_media = matches!(job, Job::Command(Cmd::Rescan | Cmd::AddRoot(_)));
            match handle(job, &lib, &links) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(err) => {
                    events.send(Event::Error(err.to_string()));
                    continue;
                }
            }
            match catalog(&lib) {
                Ok(catalog) => {
                    if let Some(watch) = &watch {
                        let paths: Vec<_> =
                            catalog.folders.iter().map(|f| f.path.clone()).collect();
                        if watched != paths {
                            watched = paths;
                            let _ = watch.send(watched.clone());
                        }
                    }
                    events.send(Event::Catalog(catalog));
                    if refresh_media {
                        let _ = media.send(shared.lock().unwrap().now);
                    }
                }
                Err(err) => events.send(Event::Error(err.to_string())),
            }
        }
    });
}

fn catalog(lib: &Library) -> Result<Catalog> {
    let playlists = lib.playlists()?;
    let mut members = std::collections::HashMap::new();
    for list in &playlists {
        let tracks = lib.query_tracks(&TrackQuery {
            view: "playlist".into(),
            playlist_id: Some(list.id),
            ..Default::default()
        })?;
        members.insert(list.id, tracks.into_iter().map(|track| track.id).collect());
    }
    Ok(Catalog {
        tracks: lib.query_tracks(&TrackQuery::default())?,
        folders: lib.folder_tree()?,
        playlists,
        members,
    })
}

fn checked(lib: &Library, expected: &Track) -> Result<Track> {
    lib.track(expected.id)?
        .filter(|current| expected.file_version.is_some() && same_target(expected, current))
        .ok_or_else(|| Error::msg("文件、路径或分轨已变化，请重新扫描后重试"))
}

pub(super) fn handle(job: Job, lib: &Library, links: &Links) -> Result<bool> {
    let Links {
        shared,
        events,
        media,
        writing,
    } = links;
    let writes = !matches!(
        job,
        Job::Quit
            | Job::Command(
                Cmd::Reload
                    | Cmd::AddRoot(_)
                    | Cmd::Rescan
                    | Cmd::CreatePlaylist(_)
                    | Cmd::AddTo(..)
                    | Cmd::RemoveFrom(..)
                    | Cmd::Export(_)
            )
    );
    let _writing = if writes {
        let closing = writing.lock().unwrap();
        if *closing {
            return Ok(false);
        }
        Some(closing)
    } else {
        None
    };
    match job {
        Job::Command(Cmd::Reload) => {}
        Job::Command(cmd @ (Cmd::AddRoot(_) | Cmd::Rescan)) => {
            let roots = if let Cmd::AddRoot(path) = cmd {
                if !Path::new(&path).is_dir() {
                    return Err(Error::msg("音乐文件夹不存在"));
                }
                vec![lib.register_root(&path)?]
            } else {
                lib.roots()?
            };
            let mut count = 0;
            for root in roots {
                if !Path::new(&root.path).is_dir() {
                    events.send(Event::Error(format!("无法访问音乐文件夹：{}", root.path)));
                    continue;
                }
                count += lib.rescan_root(root.id)?;
            }
            events.send(Event::Info(format!("扫描完成，共 {count} 首")));
        }
        Job::Command(Cmd::CreatePlaylist(name)) => {
            lib.create_playlist(name.trim())?;
        }
        Job::Command(Cmd::AddTo(id, tracks)) => lib.add_to_playlist(id, &tracks)?,
        Job::Command(Cmd::RemoveFrom(id, tracks)) => lib.remove_from_playlist(id, &tracks)?,
        Job::Command(Cmd::Export(path)) => {
            match lib.export_metadata(&path) {
                Ok(report) => {
                    events.send(Event::Metadata(format!("已导出 {} 首", report.tracks)));
                }
                Err(err) => {
                    let text = err.to_string();
                    events.send(Event::Metadata(text.clone()));
                    events.send(Event::Error(text));
                }
            }
            return Ok(false);
        }
        Job::Command(Cmd::Import(path)) => {
            let report = match lib.import_metadata(&path) {
                Ok(report) => report,
                Err(err) => {
                    let text = err.to_string();
                    events.send(Event::Metadata(text.clone()));
                    events.send(Event::Error(text));
                    return Ok(false);
                }
            };
            let mut text = format!(
                "已补上 {} 首，未改 {} 首，跳过 {} 首，失败 {} 首",
                report.filled, report.unchanged, report.skipped, report.failed
            );
            if let Some(err) = &report.first_error {
                text.push('：');
                text.push_str(err);
            }
            events.send(Event::Metadata(text));
            return Ok(report.filled > 0 || report.failed > 0);
        }
        Job::Command(Cmd::Like(ids, liked)) => {
            let mut failed = Vec::new();
            for id in &ids {
                if let Err(err) = lib.set_liked(*id, liked) {
                    failed.push(err.to_string());
                }
            }
            if let Some(msg) = failed.first() {
                let text = if failed.len() == 1 {
                    format!("没能更新喜欢：{msg}")
                } else {
                    format!("{} 首没能更新喜欢：{msg}", failed.len())
                };
                events.send(Event::Error(text));
            }
        }
        job => {
            let id = match job {
                Job::Command(Cmd::Edit(track, edit)) => {
                    checked(lib, &track)?;
                    lib.update_tags(track.id, edit)?.id
                }
                Job::Command(Cmd::Rename(track, name)) => {
                    checked(lib, &track)?;
                    lib.rename_track(track.id, Some(name))?.id
                }
                Job::Command(Cmd::Move(track, folder)) => {
                    checked(lib, &track)?;
                    lib.move_track(track.id, &folder)?.id
                }
                Job::Command(Cmd::Delete(tracks)) => {
                    // 先校验整批，避免最后一项失效或属于 CUE 时已删除前几项。
                    let mut ids = Vec::with_capacity(tracks.len());
                    for track in tracks {
                        if checked(lib, &track)?.cue_index.is_some() {
                            return Err(Error::msg("CUE 分轨不能单独删除整轨文件"));
                        }
                        ids.push(track.id);
                    }
                    // crates/core/src/library.rs：部分失败时其余文件已经删掉，仍要刷新列表和播放条。
                    if let Err(err) = lib.delete_tracks(&ids, true) {
                        events.send(Event::Error(err.to_string()));
                    }
                    // 暂停时控制线程不会轮询；删除暂停曲目要主动清空播放条。
                    // 控制线程也在这把锁内发布播放状态，这里再取快照，避免盖掉刚切的歌。
                    let mut session = shared.lock().unwrap();
                    if session.now.id.is_some_and(|id| ids.contains(&id)) {
                        let snapshot = lib.player_snapshot()?;
                        if snapshot.track_id.is_none() {
                            session.now.select(None);
                            events.send(Event::Player(snapshot));
                        }
                    }
                    return Ok(true);
                }
                Job::Found(request, found) => {
                    if !request.valid(&shared.lock().unwrap()) {
                        return Ok(false);
                    }
                    let found = match found {
                        Ok(found) => found,
                        Err(err) if request.automatic.is_some() => {
                            eprintln!("[enrich] 自动补全失败：{err}");
                            return Ok(false);
                        }
                        Err(err) => return Err(err),
                    };
                    let track = checked(lib, &request.track)?;
                    let (need_lyrics, _) = Library::enrich_needs(&track);
                    if !(need_lyrics && found.lyrics.is_some()
                        || !track.has_cover && found.cover.is_some()
                        || track.album.trim().is_empty() && found.album.is_some()
                        || track.artist.trim().is_empty() && found.artist.is_some())
                    {
                        if request.automatic.is_none() {
                            events.send(Event::Info("没有可补全的内容".into()));
                        }
                        return Ok(false);
                    }
                    let updated = lib.apply_enrichment(request.track, found, need_lyrics)?;
                    events.send(Event::Info(format!("已补全：{}", updated.title)));
                    updated.id
                }
                _ => unreachable!("播放指令由控制线程处理"),
            };
            let mut session = shared.lock().unwrap();
            if session.now.id == Some(id) {
                session.now.select(Some(id));
                let _ = media.send(session.now);
            }
        }
    }
    Ok(true)
}

pub(super) fn watch_thread(jobs: Sender<Job>, events: Events) -> Sender<Vec<String>> {
    let (tx, rx) = mpsc::channel::<Vec<String>>();
    thread::spawn(move || {
        let mut watcher = None;
        loop {
            let paths = if let Some(watch) = &watcher {
                if watch::FolderWatch::wait_debounced(watch, Duration::from_secs(2))
                    && jobs.send(Job::Command(Cmd::Rescan)).is_err()
                {
                    break;
                }
                match rx.try_recv() {
                    Ok(paths) => paths,
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            } else {
                let Ok(paths) = rx.recv() else { break };
                paths
            };
            watcher = match watch::FolderWatch::start(&paths) {
                Ok(watch) => Some(watch),
                Err(err) => {
                    events.send(Event::Error(err.to_string()));
                    None
                }
            };
        }
    });
    tx
}
