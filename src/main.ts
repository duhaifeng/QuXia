import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import { open as tauriOpen } from '@tauri-apps/plugin-dialog';
import { iconButton, icons } from './icons';
import './style.css';

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
let previewPlaying = false;
let previewTrackId = 1;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    if (!inTauri) {
        return previewInvoke(cmd, args) as T;
    }
    return tauriInvoke<T>(cmd, args);
}

async function open(options: { directory: boolean; multiple: boolean }): Promise<string | string[] | null> {
    if (!inTauri) return '/tmp/quxia-music';
    return tauriOpen(options);
}

function previewInvoke(cmd: string, args?: Record<string, unknown>): unknown {
    const demo: Track = {
        id: 1,
        path: '/tmp/quxia-music/Demo Artist - Demo Song.wav',
        title: 'Demo Song',
        artist: 'Demo Artist',
        album: 'Demo Album',
        duration_ms: 2000,
        track_number: 1,
        file_name: 'Demo Artist - Demo Song.wav',
        folder: '/tmp/quxia-music',
        cue_index: null,
    };
    switch (cmd) {
        case 'get_settings':
            return { auto_enrich: true, lyrics_visible: true, volume: 0.85 };
        case 'query_tracks':
            return [demo];
        case 'folder_tree':
            return [{ name: 'quxia-music', path: '/tmp/quxia-music', root_id: 1, children: [] }];
        case 'list_albums':
            return [{ name: 'Demo Album', extra: 'Demo Artist', count: 1 }];
        case 'list_artists':
            return [{ name: 'Demo Artist', extra: '', count: 1 }];
        case 'list_playlists':
            return [{ id: 1, name: '默认列表', count: 0 }];
        case 'player_snapshot':
        case 'play_tracks':
        case 'toggle_playback':
        case 'next_track':
        case 'prev_track':
        case 'seek':
        case 'set_volume':
            if (cmd === 'play_tracks') {
                previewPlaying = true;
                previewTrackId = Number(args?.startId ?? 1);
            }
            if (cmd === 'toggle_playback') previewPlaying = !previewPlaying;
            return { track_id: previewTrackId, playing: previewPlaying, position_ms: 0, duration_ms: 2000, volume: 0.85, queue: [1], queue_index: 0 };
        case 'lyrics_for':
            return { source: 'preview', lines: [{ time_ms: 0, text: '第一句' }, { time_ms: 1000, text: '第二句' }], plain: '' };
        case 'cover_data_url':
            return null;
        default:
            return args ? null : null;
    }
}

type Track = {
    id: number;
    path: string;
    title: string;
    artist: string;
    album: string;
    duration_ms: number;
    track_number: number | null;
    file_name: string;
    folder: string;
    cue_index: number | null;
};

type NamedCount = { name: string; extra: string; count: number };
type Playlist = { id: number; name: string; count: number };
type FolderNode = { name: string; path: string; root_id: number; children: FolderNode[] };
type LyricLine = { time_ms: number; text: string };
type LyricsPayload = { source: string; lines: LyricLine[]; plain: string };
type PlayerSnapshot = {
    track_id: number | null;
    playing: boolean;
    position_ms: number;
    duration_ms: number;
    volume: number;
};
type Settings = { auto_enrich: boolean; lyrics_visible: boolean; volume: number };

const state = {
    tab: 'folder' as 'folder' | 'album' | 'artist' | 'playlist',
    tracks: [] as Track[],
    selected: new Set<number>(),
    query: {
        view: 'all',
        root_id: null as number | null,
        folder: null as string | null,
        album: null as string | null,
        artist: null as string | null,
        playlist_id: null as number | null,
        search: '',
        sort: 'title',
        desc: false,
    },
    snapshot: null as PlayerSnapshot | null,
    lyrics: null as LyricsPayload | null,
    settings: { auto_enrich: true, lyrics_visible: true, volume: 0.85 } as Settings,
    status: '',
};

const app = document.querySelector('#app')!;

function fmt(ms: number): string {
    const total = Math.max(0, Math.floor(ms / 1000));
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m}:${s.toString().padStart(2, '0')}`;
}

async function refreshSide() {
    await refreshTracks();
    render();
}

async function refreshTracks() {
    state.tracks = await invoke('query_tracks', {
        query: {
            ...state.query,
            search: state.query.search || null,
        },
    });
}

async function loadLyrics(trackId: number | null) {
    if (!trackId) {
        state.lyrics = null;
        return;
    }
    state.lyrics = await invoke('lyrics_for', { trackId });
}

function selectedIds(): number[] {
    return [...state.selected];
}

function currentTrack(): Track | undefined {
    const id = state.snapshot?.track_id;
    return state.tracks.find((t) => t.id === id);
}

function paintSelection() {
    app.querySelectorAll('tbody tr').forEach((el) => {
        const id = Number((el as HTMLElement).dataset.id);
        el.classList.toggle('selected', state.selected.has(id));
        el.classList.toggle('playing', state.snapshot?.track_id === id);
    });
}

async function playFrom(track: Track) {
    try {
        const ids = state.tracks.map((t) => t.id);
        state.snapshot = await invoke('play_tracks', { ids, startId: track.id });
        await loadLyrics(track.id);
        state.status = '';
        await render();
        if (state.settings.auto_enrich) {
            invoke('enrich_track', { trackId: track.id })
                .then(async () => {
                    if (state.snapshot?.track_id !== track.id) return;
                    await refreshTracks();
                    await loadLyrics(track.id);
                    await render();
                })
                .catch(() => undefined);
        }
    } catch (error) {
        state.status = String(error);
        await render();
    }
}

function renderTree(nodes: FolderNode[]): string {
    return nodes
        .map((node) => {
            const kids = node.children.length ? `<div>${renderTree(node.children)}</div>` : '';
            const active = state.query.folder === node.path ? 'active' : '';
            return `<details open><summary class="leaf ${active}" data-folder="${node.path}" data-root="${node.root_id}"><span class="ico">${icons.folder}</span>${escapeHtml(node.name)}</summary>${kids}</details>`;
        })
        .join('');
}

async function render() {
    const [tree, albums, artists, playlists] = await Promise.all([
        invoke<FolderNode[]>('folder_tree'),
        invoke<NamedCount[]>('list_albums'),
        invoke<NamedCount[]>('list_artists'),
        invoke<Playlist[]>('list_playlists'),
    ]);
    const lyricsOn = state.settings.lyrics_visible;
    const snap = state.snapshot;
    const playing = currentTrack();
    const cover = playing ? await invoke<string | null>('cover_data_url', { trackId: playing.id }) : null;
    const currentLine = (() => {
        if (!state.lyrics?.lines.length || !snap) return -1;
        let idx = -1;
        state.lyrics.lines.forEach((line, i) => {
            if (line.time_ms <= snap.position_ms) idx = i;
        });
        return idx;
    })();
    const sortMark = (key: string) =>
        state.query.sort === key ? `<span class="ico sort">${state.query.desc ? icons.chevronDown : icons.chevronUp}</span>` : '';
    const volumeIcon = (snap?.volume ?? state.settings.volume) <= 0.001 ? icons.volumeMute : icons.volume;

    app.innerHTML = `
      <div class="shell">
        <div class="toolbar">
          ${iconButton('add-root', icons.folderPlus, '添加文件夹')}
          ${iconButton('rescan', icons.refresh, '重新扫描')}
          ${iconButton('new-playlist', icons.listPlus, '新建播放列表')}
          ${iconButton('toggle-lyrics', lyricsOn ? icons.lyrics : icons.lyricsOff, lyricsOn ? '隐藏歌词' : '显示歌词', lyricsOn ? 'active' : '')}
          ${iconButton('auto-enrich', icons.sparkles, state.settings.auto_enrich ? '关闭自动补全' : '打开自动补全', state.settings.auto_enrich ? 'active' : '')}
          <label class="search-box" title="搜索">
            <span class="ico">${icons.search}</span>
            <input id="search" placeholder="搜索标题 / 艺人 / 专辑" value="${state.query.search}" />
          </label>
          <span class="status">${state.status}</span>
        </div>
        <div class="main ${lyricsOn ? '' : 'no-lyrics'}">
          <aside class="sidebar">
            <div class="tabs">
              <button data-tab="folder" class="icon-btn ${state.tab === 'folder' ? 'active' : ''}" title="文件夹" aria-label="文件夹">${icons.folder}</button>
              <button data-tab="album" class="icon-btn ${state.tab === 'album' ? 'active' : ''}" title="专辑" aria-label="专辑">${icons.disc}</button>
              <button data-tab="artist" class="icon-btn ${state.tab === 'artist' ? 'active' : ''}" title="艺人" aria-label="艺人">${icons.artist}</button>
              <button data-tab="playlist" class="icon-btn ${state.tab === 'playlist' ? 'active' : ''}" title="播放列表" aria-label="播放列表">${icons.playlist}</button>
            </div>
            ${
                state.tab === 'folder'
                    ? `<div class="tree">${renderTree(tree) || `<div class="muted empty"><span class="ico">${icons.folder}</span>还没有文件夹</div>`}</div>`
                    : `<ul class="side-list">${
                          state.tab === 'album'
                              ? albums.map((a) => `<li data-album="${a.name === '未知专辑' ? '' : a.name}" class="${state.query.album === (a.name === '未知专辑' ? '' : a.name) ? 'active' : ''}"><span class="ico">${icons.disc}</span><span class="grow">${escapeHtml(a.name)}</span><span class="muted">${a.count}</span></li>`).join('')
                              : state.tab === 'artist'
                                ? artists.map((a) => `<li data-artist="${a.name === '未知艺人' ? '' : a.name}" class="${state.query.artist === (a.name === '未知艺人' ? '' : a.name) ? 'active' : ''}"><span class="ico">${icons.artist}</span><span class="grow">${escapeHtml(a.name)}</span><span class="muted">${a.count}</span></li>`).join('')
                                : playlists.map((p) => `<li data-playlist="${p.id}" class="${state.query.playlist_id === p.id ? 'active' : ''}"><span class="ico">${icons.playlist}</span><span class="grow">${escapeHtml(p.name)}</span><span class="muted">${p.count}</span></li>`).join('')
                      }</ul>`
            }
          </aside>
          <section class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th data-sort="track_number" title="曲号"><span class="th-label"><span class="ico">${icons.hash}</span>曲号</span>${sortMark('track_number')}</th>
                  <th data-sort="title" title="标题"><span class="th-label"><span class="ico">${icons.music}</span>标题</span>${sortMark('title')}</th>
                  <th data-sort="artist" title="艺人"><span class="th-label"><span class="ico">${icons.artist}</span>艺人</span>${sortMark('artist')}</th>
                  <th data-sort="album" title="专辑"><span class="th-label"><span class="ico">${icons.disc}</span>专辑</span>${sortMark('album')}</th>
                  <th data-sort="duration_ms" title="时长"><span class="th-label"><span class="ico">${icons.clock}</span>时长</span>${sortMark('duration_ms')}</th>
                  <th data-sort="file_name" title="文件"><span class="th-label"><span class="ico">${icons.file}</span>文件</span>${sortMark('file_name')}</th>
                </tr>
              </thead>
              <tbody>
                ${state.tracks
                    .map(
                        (track) => `<tr data-id="${track.id}" class="${state.selected.has(track.id) ? 'selected' : ''} ${snap?.track_id === track.id ? 'playing' : ''}">
                          <td>${snap?.track_id === track.id ? `<span class="ico playing-mark">${icons.play}</span>` : (track.track_number ?? '')}</td>
                          <td>${escapeHtml(track.title)}</td>
                          <td>${escapeHtml(track.artist)}</td>
                          <td>${escapeHtml(track.album)}</td>
                          <td>${fmt(track.duration_ms)}</td>
                          <td class="muted">${escapeHtml(track.file_name)}</td>
                        </tr>`,
                    )
                    .join('')}
              </tbody>
            </table>
          </section>
          ${
              lyricsOn
                  ? `<aside class="lyrics">
                        <div class="lyrics-head"><span class="ico">${icons.lyrics}</span></div>
                        ${
                        state.lyrics?.lines.length
                            ? state.lyrics.lines
                                  .map((line, i) => `<div class="lyric-line ${i === currentLine ? 'current' : ''}">${escapeHtml(line.text)}</div>`)
                                  .join('')
                            : `<div class="muted">${escapeHtml(state.lyrics?.plain || '没有歌词')}</div>`
                    }</aside>`
                  : ''
          }
        </div>
        <div class="transport">
          ${iconButton('prev', icons.prev, '上一首')}
          ${iconButton('toggle', snap?.playing ? icons.pause : icons.play, snap?.playing ? '暂停' : '播放', 'primary')}
          ${iconButton('next', icons.next, '下一首')}
          <div class="now">
            ${cover ? `<img src="${cover}" alt="" />` : `<div class="cover-fallback ico">${icons.music}</div>`}
            <div>
              <div>${escapeHtml(playing?.title || '未播放')}</div>
              <div class="muted">${escapeHtml(playing?.artist || '')}</div>
            </div>
          </div>
          <span>${fmt(snap?.position_ms || 0)}</span>
          <input class="seek" id="seek" type="range" min="0" max="${snap?.duration_ms || 0}" value="${snap?.position_ms || 0}" />
          <span>${fmt(snap?.duration_ms || 0)}</span>
          <span class="ico volume-ico">${volumeIcon}</span>
          <input id="volume" type="range" min="0" max="1" step="0.01" value="${snap?.volume ?? state.settings.volume}" />
        </div>
      </div>
    `;
    bind();
}

function escapeHtml(value: string): string {
    return value
        .replaceAll('&', '&amp;')
        .replaceAll('<', '&lt;')
        .replaceAll('>', '&gt;')
        .replaceAll('"', '&quot;');
}

function bind() {
    app.querySelector('#add-root')?.addEventListener('click', async () => {
        const folder = await open({ directory: true, multiple: false });
        if (typeof folder === 'string') {
            state.status = '正在扫描…';
            render();
            await invoke('add_root', { path: folder });
            state.status = '扫描完成';
            await refreshSide();
        }
    });
    app.querySelector('#rescan')?.addEventListener('click', async () => {
        state.status = '正在扫描…';
        await invoke('rescan_all');
        state.status = '扫描完成';
        await refreshSide();
    });
    app.querySelector('#new-playlist')?.addEventListener('click', async () => {
        const name = prompt('播放列表名称');
        if (name) {
            await invoke('create_playlist', { name });
            await refreshSide();
        }
    });
    app.querySelector('#toggle-lyrics')?.addEventListener('click', async () => {
        state.settings.lyrics_visible = !state.settings.lyrics_visible;
        await invoke('save_settings', { settings: state.settings });
        render();
    });
    app.querySelector('#auto-enrich')?.addEventListener('click', async () => {
        state.settings.auto_enrich = !state.settings.auto_enrich;
        await invoke('save_settings', { settings: state.settings });
        render();
    });
    app.querySelector('#search')?.addEventListener('change', async (event) => {
        state.query.search = (event.target as HTMLInputElement).value;
        await refreshTracks();
        render();
    });
    app.querySelectorAll('[data-tab]').forEach((el) => {
        el.addEventListener('click', async () => {
            state.tab = (el as HTMLElement).dataset.tab as typeof state.tab;
            state.query.view = 'all';
            await refreshTracks();
            render();
        });
    });
    app.querySelectorAll('[data-folder]').forEach((el) => {
        el.addEventListener('click', async (event) => {
            event.preventDefault();
            const node = el as HTMLElement;
            state.query.view = 'folder';
            state.query.folder = node.dataset.folder || null;
            state.query.root_id = Number(node.dataset.root);
            await refreshTracks();
            render();
        });
    });
    app.querySelectorAll('[data-album]').forEach((el) => {
        el.addEventListener('click', async () => {
            state.query.view = 'album';
            state.query.album = (el as HTMLElement).dataset.album || '';
            await refreshTracks();
            render();
        });
    });
    app.querySelectorAll('[data-artist]').forEach((el) => {
        el.addEventListener('click', async () => {
            state.query.view = 'artist';
            state.query.artist = (el as HTMLElement).dataset.artist || '';
            await refreshTracks();
            render();
        });
    });
    app.querySelectorAll('[data-playlist]').forEach((el) => {
        el.addEventListener('click', async () => {
            state.query.view = 'playlist';
            state.query.playlist_id = Number((el as HTMLElement).dataset.playlist);
            await refreshTracks();
            render();
        });
    });
    app.querySelectorAll('th[data-sort]').forEach((el) => {
        el.addEventListener('click', async () => {
            const sort = (el as HTMLElement).dataset.sort || 'title';
            state.query.desc = state.query.sort === sort ? !state.query.desc : false;
            state.query.sort = sort;
            await refreshTracks();
            render();
        });
    });
    const table = app.querySelector('.table-wrap');
    table?.addEventListener('click', (event) => {
        const row = (event.target as HTMLElement).closest('tbody tr') as HTMLElement | null;
        if (!row) return;
        const id = Number(row.dataset.id);
        if (!(event as MouseEvent).ctrlKey && !(event as MouseEvent).metaKey) {
            state.selected.clear();
        }
        state.selected.add(id);
        paintSelection();
    });
    table?.addEventListener('dblclick', async (event) => {
        const row = (event.target as HTMLElement).closest('tbody tr') as HTMLElement | null;
        if (!row) return;
        const id = Number(row.dataset.id);
        const track = state.tracks.find((t) => t.id === id);
        if (track) await playFrom(track);
    });
    table?.addEventListener('contextmenu', async (event) => {
        const row = (event.target as HTMLElement).closest('tbody tr') as HTMLElement | null;
        if (!row) return;
        event.preventDefault();
        const id = Number(row.dataset.id);
        state.selected.add(id);
        paintSelection();
        await showTrackMenu(id);
    });
    app.querySelector('#toggle')?.addEventListener('click', async () => {
        state.snapshot = await invoke('toggle_playback');
        render();
    });
    app.querySelector('#next')?.addEventListener('click', async () => {
        state.snapshot = await invoke('next_track');
        await loadLyrics(state.snapshot?.track_id ?? null);
        render();
    });
    app.querySelector('#prev')?.addEventListener('click', async () => {
        state.snapshot = await invoke('prev_track');
        await loadLyrics(state.snapshot?.track_id ?? null);
        render();
    });
    app.querySelector('#seek')?.addEventListener('change', async (event) => {
        state.snapshot = await invoke('seek', { positionMs: Number((event.target as HTMLInputElement).value) });
        render();
    });
    app.querySelector('#volume')?.addEventListener('change', async (event) => {
        state.snapshot = await invoke('set_volume', { volume: Number((event.target as HTMLInputElement).value) });
    });
}

async function showTrackMenu(id: number) {
    const track = state.tracks.find((t) => t.id === id);
    if (!track) return;
    const action = prompt(
        '操作：edit 改标签 / rename 按艺人-标题重命名 / move 移动 / delete 删除 / playlist 加入播放列表 / enrich 补全',
        'edit',
    );
    if (!action) return;
    try {
        if (action === 'edit') {
            const title = prompt('标题', track.title) ?? track.title;
            const artist = prompt('艺人', track.artist) ?? track.artist;
            const album = prompt('专辑', track.album) ?? track.album;
            await invoke('update_tags', { trackId: id, edit: { title, artist, album } });
        } else if (action === 'rename') {
            await invoke('rename_track', { trackId: id, newName: null });
        } else if (action === 'move') {
            const folder = await open({ directory: true, multiple: false });
            if (typeof folder === 'string') await invoke('move_track', { trackId: id, destDir: folder });
        } else if (action === 'delete') {
            if (confirm('删除所选文件？此操作会删除磁盘文件。')) {
                await invoke('delete_tracks', { ids: selectedIds().length ? selectedIds() : [id], deleteFiles: true });
            }
        } else if (action === 'playlist') {
            const playlists = await invoke<Playlist[]>('list_playlists');
            const name = prompt(`加入播放列表：${playlists.map((p) => p.name).join(' / ')}`);
            const target = playlists.find((p) => p.name === name);
            if (target) await invoke('add_to_playlist', { playlistId: target.id, trackIds: selectedIds().length ? selectedIds() : [id] });
        } else if (action === 'enrich') {
            await invoke('enrich_track', { trackId: id });
        }
        await refreshTracks();
        render();
    } catch (error) {
        state.status = String(error);
        render();
    }
}

async function boot() {
    state.settings = await invoke('get_settings');
    await refreshTracks();
    state.snapshot = await invoke('player_snapshot');
    await loadLyrics(state.snapshot?.track_id ?? null);
    render();
    setInterval(async () => {
        const snap = await invoke<PlayerSnapshot>('player_snapshot');
        const changedTrack = snap.track_id !== state.snapshot?.track_id;
        state.snapshot = snap;
        if (changedTrack) await loadLyrics(snap.track_id);
        const seek = document.querySelector('#seek') as HTMLInputElement | null;
        if (seek) seek.value = String(snap.position_ms);
        const current = document.querySelectorAll('.lyric-line');
        if (state.lyrics?.lines.length && current.length) {
            let idx = -1;
            state.lyrics.lines.forEach((line, i) => {
                if (line.time_ms <= snap.position_ms) idx = i;
            });
            current.forEach((el, i) => el.classList.toggle('current', i === idx));
        }
    }, 400);
}

boot().catch((error) => {
    app.textContent = String(error);
});
