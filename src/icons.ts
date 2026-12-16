const svg = (body: string) =>
    `<svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

export const icons = {
    folderPlus: svg('<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 11v6M9 14h6"/>'),
    refresh: svg('<path d="M21 12a9 9 0 1 1-2.6-6.4"/><path d="M21 3v6h-6"/>'),
    listPlus: svg('<path d="M8 6h13M8 12h13M8 18h13"/><path d="M3 6h.01M3 12h.01M3 18h.01"/><path d="M18 15v6M15 18h6"/>'),
    lyrics: svg('<path d="M4 19V5"/><path d="M8 19V9"/><path d="M12 19V7"/><path d="M16 19v-6"/><path d="M20 19V8"/>'),
    lyricsOff: svg('<path d="M4 19V5"/><path d="M8 19V9"/><path d="M12 19V7"/><path d="M16 19v-6"/><path d="M20 19V8"/><path d="M3 3l18 18"/>'),
    sparkles: svg('<path d="M12 3l1.2 3.8L17 8l-3.8 1.2L12 13l-1.2-3.8L7 8l3.8-1.2z"/><path d="M19 14l.7 2.1L22 17l-2.3.7L19 20l-.7-2.3L16 17l2.3-.9z"/>'),
    search: svg('<circle cx="11" cy="11" r="7"/><path d="M20 20l-3-3"/>'),
    folder: svg('<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>'),
    disc: svg('<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/>'),
    artist: svg('<circle cx="12" cy="8" r="3.5"/><path d="M5 19a7 7 0 0 1 14 0"/>'),
    playlist: svg('<path d="M8 6h13M8 12h13M8 18h9"/><path d="M3 6h.01M3 12h.01M3 18h.01"/>'),
    prev: svg('<path d="M6 6v12"/><path d="M18 6l-8 6 8 6z"/>'),
    play: svg('<path d="M8 6l11 6-11 6z"/>'),
    pause: svg('<path d="M8 6v12M16 6v12"/>'),
    next: svg('<path d="M18 6v12"/><path d="M6 6l8 6-8 6z"/>'),
    volume: svg('<path d="M4 10v4h3l4 3V7L7 10H4z"/><path d="M16 9a4 4 0 0 1 0 6"/><path d="M18.5 7a7 7 0 0 1 0 10"/>'),
    volumeMute: svg('<path d="M4 10v4h3l4 3V7L7 10H4z"/><path d="M16 10l5 5M21 10l-5 5"/>'),
    music: svg('<path d="M9 18V6l10-2v12"/><circle cx="7" cy="18" r="2.5"/><circle cx="17" cy="16" r="2.5"/>'),
    clock: svg('<circle cx="12" cy="12" r="8"/><path d="M12 8v5l3 2"/>'),
    file: svg('<path d="M7 3h7l5 5v13H7z"/><path d="M14 3v5h5"/>'),
    hash: svg('<path d="M9 4L7 20M17 4l-2 16M4 9h16M3 15h16"/>'),
    chevronUp: svg('<path d="M6 14l6-6 6 6"/>'),
    chevronDown: svg('<path d="M6 10l6 6 6-6"/>'),
};

export function iconButton(id: string, icon: string, label: string, extraClass = ''): string {
    return `<button id="${id}" class="icon-btn ${extraClass}" title="${label}" aria-label="${label}">${icon}</button>`;
}
