import init, { mount_retail, prepare_audio, restore_user_file, set_persistence_callbacks, set_replay_callback, start_game, terrain_ready } from './pkg/jimao.js';

import * as engine from './pkg/jimao.js';
import { cachedRetail, installRetail, retailInUse, validRetailPath } from './retail-store.js';

const $ = selector => document.querySelector(selector);
const status = $('#status');
const storageStatus = $('#storage');
const picker = $('#files');
const pick = $('#pick');
const resume = $('#resume');
const resumeLabel = $('#resume-label');
const fullscreen = $('#fullscreen');
const diagnostics = $('#diagnostics');
const drop = $('#drop');
const start = $('#start');
const canvas = $('#game');
const launcher = $('#launcher');
const hud = $('#hud');
const progress = $('#progress');
const folderDetail = $('#folder-detail');
const fileTotal = $('#file-total');
const steps = { browser: $('#step-browser'), folder: $('#step-folder'), start: $('#step-start') };


const RESOURCE = /\.(mix|mmx|yrm|map|ini|pkt|csf|fnt|wav|aud|shp|pal|vxl|hva|tmp|pcx|bik)$/i;

const UNUSED = /^multi\.mix$/i;

const TEXT = {
    en: {
        tagline: 'Web client',
        browserTitle: 'Check browser', folderTitle: 'Import game files', startTitle: 'Start game',
        dropHint: 'Drop your game folder here', dropSub: 'or click to choose it',
        manifest: 'GAME FILES', filesLabel: 'Files', present: 'found', absent: 'missing',
        pick: 'Choose game folder', start: 'Start game',
        engineLoading: 'Loading engine…',
        browserReady: 'Engine ready. Choose your Yuri’s Revenge folder.',
        insecure: 'Open this page over HTTPS or from localhost; WebGPU needs a secure page.',
        noGpu: 'This browser has no WebGPU. Use a recent Chrome or Edge.',
        engineFailed: error => `Could not load the engine: ${error}`,
        notIsolated: 'The game file reader needs COOP and COEP headers. Use the local server included with this package.',
        reading: 'Reading folder…',
        found: folder => `Using the game folder inside “${folder}”.`,
        noFiles: 'No game files found in that folder. Pick the Yuri’s Revenge install folder.',
        notYr: 'ra2md.mix was not found; this may not be a Yuri’s Revenge folder.',
        startReady: 'Ready. Click Start game.',
        cachedReady: 'Game files are available in browser storage.',
        importing: (n, total, name) => `Copying to browser storage ${n}/${total}: ${name}`,
        inUse: 'The game files are open in another tab of this site. Close it, then reload this page.',
        audioUnavailable: error => `Audio unavailable: ${error}`,
        startFailed: error => `Could not start: ${error}`,
        helpTitle: 'Help', helpHeading: 'Where is my game folder?', close: 'Close',
        help1: 'Pick the Yuri’s Revenge install folder: the one that contains <code>ra2md.mix</code> and <code>ra2.mix</code>.',
        help2: 'Steam / EA app installs usually live under <code>Command and Conquer Red Alert II</code> in the library folder.',
        help3: 'Choosing a parent folder is fine — the game folder inside it is found automatically.',
        help4: 'Game files are stored in this browser and are available next time you start. Choose a folder again to update the copy.',
        help5: 'Needs WebGPU: a recent Chrome or Edge works best. Large installs need as much free disk space.',
        storage: 'Settings and saves are stored in this browser for this site.',
        replayHistory: 'Local diagnostic replays',
        downloadReplay: 'Download latest replay',
        replayUnavailable: error => `Local replays are unavailable: ${error}`,
        replaySaveFailed: error => `A replay could not be saved: ${error}`,
        exitReplayFailed: 'Game exited, but a replay could not be saved. Download it from this page before closing.',
        saving: 'Saving user data…', saved: 'User data saved in this browser.',
        storageFailed: error => `User data could not be saved in this browser: ${error}`,
        exiting: 'Game exited. Finishing pending saves…',
        exited: 'Game exited and user data saved. You can close this tab.',
        exitSaveFailed: 'Game exited, but user data could not be saved. Keep this tab open; closing it may lose changes.',
        language: 'Language',
        resume: folder => `Continue with “${folder}”`,
        resumeDenied: 'The browser was not allowed to read that folder. Choose it again.',
        resumeGone: 'The remembered folder is no longer there. Choose it again.',
        fullscreen: 'Start in full screen',
        diagnostics: 'Copy diagnostics', copied: 'Copied', copyFailed: 'Copy failed; see the browser console',
    },
    ko: {
        tagline: '웹 클라이언트',
        browserTitle: '브라우저 확인', folderTitle: '게임 자료 가져오기', startTitle: '게임 시작',
        dropHint: '게임 폴더를 여기로 끌어오십시오', dropSub: '또는 눌러서 선택하십시오',
        manifest: '게임 자료', filesLabel: '파일', present: '있음', absent: '없음',
        pick: '게임 폴더 선택', start: '게임 시작',
        engineLoading: '게임을 불러오는 중…',
        browserReady: '게임이 준비되었습니다. 유리의 복수 설치 폴더를 선택하십시오.',
        insecure: 'WebGPU를 사용하려면 HTTPS나 localhost에서 이 페이지를 여십시오.',
        noGpu: '이 브라우저는 WebGPU를 지원하지 않습니다. 최신 Chrome 또는 Edge를 사용하십시오.',
        engineFailed: error => `게임을 불러올 수 없습니다. ${error}`,
        notIsolated: '게임 파일을 읽으려면 COOP와 COEP 응답 헤더가 필요합니다. 이 패키지의 로컬 서버를 사용하십시오.',
        reading: '폴더를 읽는 중…',
        found: folder => `“${folder}” 안의 게임 폴더를 사용합니다.`,
        noFiles: '이 폴더에 게임 파일이 없습니다. 유리의 복수 설치 폴더를 선택하십시오.',
        notYr: 'ra2md.mix 파일을 찾을 수 없습니다. 유리의 복수 설치 폴더인지 확인하십시오.',
        startReady: '준비되었습니다. 게임 시작을 누르십시오.',
        cachedReady: '브라우저 저장소에 게임 파일이 있습니다.',
        importing: (n, total, name) => `브라우저 저장소에 복사 중 ${n}/${total} · ${name}`,
        inUse: '다른 탭에서 게임 파일을 사용 중입니다. 그 탭을 닫고 이 페이지를 다시 여십시오.',
        audioUnavailable: error => `소리를 재생할 수 없습니다. ${error}`,
        startFailed: error => `게임을 시작할 수 없습니다. ${error}`,
        helpTitle: '도움말', helpHeading: '게임 폴더는 어디에 있습니까?', close: '닫기',
        help1: '<code>ra2md.mix</code>와 <code>ra2.mix</code>가 들어 있는 유리의 복수 설치 폴더를 선택하십시오.',
        help2: 'Steam이나 EA app으로 설치한 경우 라이브러리의 <code>Command and Conquer Red Alert II</code> 폴더를 확인하십시오.',
        help3: '상위 폴더를 선택하면 그 안에서 게임 폴더를 찾습니다.',
        help4: '게임 파일은 다음 시작 때도 이 브라우저에서 사용할 수 있습니다. 사본을 갱신하려면 폴더를 다시 선택하십시오.',
        help5: 'WebGPU를 지원하는 최신 Chrome 또는 Edge를 사용하십시오. 복사할 파일만큼 저장 공간이 필요합니다.',
        storage: '설정과 저장된 대전은 이 브라우저에 보관됩니다.',
        replayHistory: '로컬 진단 리플레이',
        downloadReplay: '최근 리플레이 내려받기',
        replayUnavailable: error => `로컬 리플레이를 열 수 없습니다. ${error}`,
        replaySaveFailed: error => `리플레이를 저장할 수 없습니다. ${error}`,
        exitReplayFailed: '게임은 끝났지만 리플레이를 저장할 수 없습니다. 탭을 닫기 전에 내려받으십시오.',
        saving: '사용자 자료를 저장하는 중…', saved: '사용자 자료를 브라우저에 저장했습니다.',
        storageFailed: error => `브라우저에 사용자 자료를 저장할 수 없습니다. ${error}`,
        exiting: '게임이 끝났습니다. 남은 자료를 저장하는 중…',
        exited: '게임이 끝났으며 자료를 저장했습니다. 이 탭을 닫아도 됩니다.',
        exitSaveFailed: '게임은 끝났지만 자료를 저장할 수 없습니다. 자료를 잃지 않으려면 이 탭을 열어 두십시오.',
        language: '언어',
        modeSingle: '단독 게임입니다. 게임 파일은 이 컴퓨터에 보관됩니다.',
        modeOnline: '게임 파일은 이 컴퓨터에 보관됩니다. 온라인 참가에는 JOL 대전방 초대 링크를 사용하십시오.',
        resume: folder => `“${folder}”에서 계속`,
        resumeDenied: '브라우저가 폴더를 읽을 수 없습니다. 폴더를 다시 선택하십시오.',
        resumeGone: '이전에 사용한 폴더를 찾을 수 없습니다. 폴더를 다시 선택하십시오.',
        fullscreen: '전체 화면으로 시작',
        diagnostics: '진단 정보 복사', copied: '복사했습니다', copyFailed: '복사에 실패했습니다. 브라우저 콘솔을 확인하십시오.',
    },
};
const LANGUAGE_STORAGE_KEY = 'jimao-lang';

function supportedLanguage(tag) {
    const primary = tag?.trim().toLowerCase().split(/[-_]/)[0];
    return primary === 'en' || primary === 'ko' ? primary : undefined;
}

let savedLanguage;
try { savedLanguage = localStorage.getItem(LANGUAGE_STORAGE_KEY); } catch {}
let lang = supportedLanguage(savedLanguage)
    ?? (navigator.languages ?? [navigator.language]).map(supportedLanguage).find(Boolean)
    ?? 'en';
if (savedLanguage && !supportedLanguage(savedLanguage)) {
    try { localStorage.removeItem(LANGUAGE_STORAGE_KEY); } catch {}
}

const modeEnglish = $('#mode').textContent;
const online = typeof globalThis.jimaoJolConnect === 'function';

const live = new Map();
function render(element, key, args) {
    const value = TEXT[lang][key];
    element.textContent = typeof value === 'function' ? value(...args) : value;
}
function say(element, key, ...args) {
    live.set(element, [key, args]);
    render(element, key, args);
}
function applyLanguage() {
    document.documentElement.lang = lang;
    document.documentElement.dataset.jimaoInterfaceLanguage = lang;
    for (const element of document.querySelectorAll('[data-i18n]')) element.textContent = TEXT[lang][element.dataset.i18n];
    for (const element of document.querySelectorAll('[data-i18n-html]')) element.innerHTML = TEXT[lang][element.dataset.i18nHtml];
    $('#mode').textContent = lang === 'en' ? modeEnglish : TEXT[lang][online ? 'modeOnline' : 'modeSingle'];
    $('#lang').value = lang;
    $('#lang').setAttribute('aria-label', TEXT[lang].language);
    for (const [element, [key, args]] of live) render(element, key, args);
}
$('#lang').addEventListener('change', event => {
    const requested = supportedLanguage(event.target.value);
    if (!requested) return;
    lang = requested;
    try { localStorage.setItem(LANGUAGE_STORAGE_KEY, lang); } catch {}
    applyLanguage();
});
const help = $('#help');
$('#help-toggle').addEventListener('click', () => help.showModal());
help.addEventListener('click', event => { if (event.target === help) help.close(); });
applyLanguage();

fullscreen.closest('label').hidden = !document.fullscreenEnabled;
try { fullscreen.checked = localStorage.getItem('jimao-fullscreen') === '1'; } catch {}
fullscreen.addEventListener('change', () => {
    try { localStorage.setItem('jimao-fullscreen', fullscreen.checked ? '1' : '0'); } catch {}
});

let workers = 0;

async function diagnosticReport() {
    const lines = [
        `JIMAO ${$('#build').textContent}`,
        `Browser: ${navigator.userAgent}`,
        `Screen: ${screen.width}×${screen.height} @${devicePixelRatio}x, window ${innerWidth}×${innerHeight}`,
        `CPU threads: ${navigator.hardwareConcurrency ?? '?'}, memory: ${navigator.deviceMemory ?? '?'} GB, secure: ${isSecureContext}`,
        `Workers: ${workers}, cross-origin isolated: ${globalThis.crossOriginIsolated ?? '?'}`,
    ];
    try {
        const adapter = await navigator.gpu?.requestAdapter();
        if (!adapter) lines.push('WebGPU: no adapter');
        else {
            const { vendor, architecture, device, description } = adapter.info ?? {};
            const { maxTextureDimension2D, maxBufferSize, maxStorageBufferBindingSize } = adapter.limits;
            lines.push(`WebGPU: ${[vendor, architecture, device, description].filter(Boolean).join(' / ') || 'adapter'}`,
                `WebGPU limits: texture ${maxTextureDimension2D}, buffer ${formatSize(maxBufferSize)}, storage binding ${formatSize(maxStorageBufferBindingSize)}`);
        }
    } catch (error) { lines.push(`WebGPU: ${error}`); }
    try {
        const { usage, quota } = await navigator.storage.estimate();
        lines.push(`Storage: ${formatSize(usage)} of ${formatSize(quota)}, persisted: ${await navigator.storage.persisted()}`);
    } catch (error) { lines.push(`Storage: ${error}`); }
    const checks = [...document.querySelectorAll('#checks div')].map(row => `${row.firstElementChild.textContent} ${row.lastElementChild.textContent}`);
    lines.push(`Game files: ${checks.join(', ')}`, `Status: ${status.textContent}`);
    if (folderDetail.textContent) lines.push(`Folder: ${folderDetail.textContent}`);
    return lines.join('\n');
}
diagnostics.addEventListener('click', async () => {
    const report = await diagnosticReport();
    let key = 'copied';
    try { await navigator.clipboard.writeText(report); }
    catch { console.info(report); key = 'copyFailed'; }
    diagnostics.textContent = TEXT[lang][key];
    setTimeout(() => { diagnostics.textContent = TEXT[lang].diagnostics; }, 2500);
});

function setStatus(tone, key, ...args) {
    status.dataset.tone = tone;
    say(status, key, ...args);
}
function setFolder(tone, key, ...args) {
    folderDetail.className = tone;
    if (key) say(folderDetail, key, ...args);
    else { live.delete(folderDetail); folderDetail.textContent = ''; }
}
const setStep = (step, state) => { step.dataset.state = state; };

function showManifest(top, total = '—') {
    for (const cell of document.querySelectorAll('#checks [data-file]')) {
        if (!top) { live.delete(cell); cell.className = 'idle'; cell.textContent = '—'; continue; }
        const present = top.has(cell.dataset.file);
        cell.className = present ? 'ok' : 'missing';
        say(cell, present ? 'present' : 'absent');
    }
    fileTotal.className = top ? '' : 'idle';
    fileTotal.textContent = total;
}

function ready(canStart) {
    start.disabled = !canStart;
    start.classList.toggle('primary', canStart);
    pick.classList.toggle('primary', !canStart && resume.hidden);
    pick.classList.toggle('secondary', canStart);
}

let started = false;
let hudTimer;
const show = message => {
    if (message === 'Exited') { void finishExit(); return; }
    if (!started) {
        live.delete(status);
        status.textContent = message;
        return;
    }
    hud.hidden = false;
    hud.classList.remove('fade');
    hud.textContent = message;
    clearTimeout(hudTimer);
    hudTimer = setTimeout(() => hud.classList.add('fade'), 5000);
};

let database;
let storageFailed = false;
let pending = 0;
let saveQueue = Promise.resolve();
let exiting = false;
async function finishExit() {
    if (exiting) return;
    exiting = true;
    clearTimeout(hudTimer);
    canvas.hidden = true;
    hud.hidden = false;
    hud.classList.remove('fade');
    say(hud, 'exiting');
    await Promise.all([saveQueue, replayQueue]);
    if (replayFallback) {
        launcher.classList.remove('leaving');
        launcher.hidden = false;
        start.disabled = true;
        $('#local-replays').open = true;
    }
    if (storageFailed) { say(hud, 'exitSaveFailed'); return; }
    if (replayFallback) { say(hud, 'exitReplayFailed'); return; }

    say(hud, 'exited');
    window.close();
}
const storageError = error => {
    storageFailed = true;
    say(storageStatus, 'storageFailed', error.message || String(error));
};
function storageTransaction(operation) {
    return new Promise((resolve, reject) => {
        const tx = database.transaction('files', 'readwrite');
        operation(tx.objectStore('files'));
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error || new Error('Storage transaction aborted'));
    });
}
function persist(operation) {
    if (!database) { storageError(new Error('Storage unavailable')); return; }
    pending++;
    say(storageStatus, 'saving');
    saveQueue = saveQueue.then(() => storageTransaction(operation)).catch(storageError).finally(() => {
        pending--;
        if (!pending && !storageFailed) say(storageStatus, 'saved');
    });
}
function readStorage(request) {
    return new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
}
async function installPackagedMap() {
    const name = 'Sableline_Relay_16.map';
    const folder = '/saves/profile/Maps/';
    const path = folder + name;
    const receipt = folder + '.Sableline_Relay_16.installed';
    const keys = database ? await readStorage(database.transaction('files').objectStore('files').getAllKeys()) : [];
    if (keys.includes(receipt)) return;

    const modified = Date.now();
    let map;
    if (!keys.some(key => key.startsWith(folder) && key.slice(folder.length).toLowerCase() === name.toLowerCase())) {
        const response = await fetch('Maps/' + name);
        if (!response.ok) throw new Error(`Could not fetch ${name} (HTTP ${response.status})`);
        map = {path, bytes: new Uint8Array(await response.arrayBuffer()), modified};
    }
    if (database) {
        try {

            await storageTransaction(store => {
                if (map) store.add(map);
                store.add({path: receipt, bytes: new Uint8Array(), modified});
            });
            return;
        } catch (error) {
            if (error.name === 'ConstraintError') return;
            storageError(error);
        }
    }
    if (map) restore_user_file(map.path, map.bytes, modified);
}
async function restore() {
    database = await new Promise((resolve, reject) => {
        const request = indexedDB.open('jimao-wasm-user-data', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('files', { keyPath: 'path' });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('Close other game tabs to open storage'));
    }).catch(storageError);
    try { await installPackagedMap(); } catch (error) { console.warn('Packaged skirmish map unavailable', error); }
    if (!database) return;
    const records = await readStorage(database.transaction('files').objectStore('files').getAll());
    for (const { path, bytes, modified } of records) restore_user_file(path, new Uint8Array(bytes), modified);
}



let replayDb;
let replayQueue = Promise.resolve();
let replayPending = 0;
let replayFallback;
let replayDownloadUrl;
function replayTransaction(mode, operation) {
    return new Promise((resolve, reject) => {
        const tx = replayDb.transaction('segments', mode);
        let result;
        tx.oncomplete = () => resolve(result);
        tx.onerror = tx.onabort = () => reject(tx.error || new Error('Replay storage transaction aborted'));
        operation(tx.objectStore('segments'), value => { result = value; });
    });
}
function setReplayDownload(replay) {
    if (replayDownloadUrl) URL.revokeObjectURL(replayDownloadUrl);
    replayDownloadUrl = undefined;
    const link = $('#download-replay');
    link.hidden = !replay;
    link.removeAttribute('href');
    if (replay) {
        replayDownloadUrl = URL.createObjectURL(replay.blob);
        link.href = replayDownloadUrl;
        link.download = replay.name;
    }
}
async function openReplayArchive() {
    replayDb = await new Promise((resolve, reject) => {
        const request = indexedDB.open('jimao-wasm-replays', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('segments', { autoIncrement: true });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('Close other game tabs to open replay storage'));
    });
    const latest = await replayTransaction('readonly', (store, receive) => {
        const read = store.openCursor(null, 'prev');
        read.onsuccess = () => receive(read.result?.value);
    });
    setReplayDownload(latest);
}
async function startReplayCapture() {

    set_replay_callback(recordReplay);
    try {
        await openReplayArchive();
    } catch (error) {
        say($('#replay-status'), 'replayUnavailable', error.message || String(error));
    }
}
function recordReplay(name, bytes) {

    const replay = { name, blob: new Blob([bytes], { type: 'application/json' }) };
    replayPending++;
    replayQueue = replayQueue.then(() => replayTransaction('readwrite', store => {
        store.clear();
        store.add(replay);
    })).then(() => {
        replayFallback = undefined;
        setReplayDownload(replay);
        $('#replay-status').textContent = '';
    }).catch(error => {


        replayFallback = replay;
        setReplayDownload(replayFallback);
        say($('#replay-status'), 'replaySaveFailed', error.message || String(error));
    }).finally(() => { replayPending--; });
}


let selection = [];
let usesCache = false;
const formatSize = bytes => bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;



function choose(entries) {
    const depth = path => path.split('/').length;
    const key = entries.filter(([path]) => /(^|\/)ra2md\.mix$/i.test(path)).sort((a, b) => depth(a[0]) - depth(b[0]))[0];
    let root;
    if (key) root = key[0].slice(0, key[0].length - 'ra2md.mix'.length);
    else {

        const first = entries[0]?.[0].split('/')[0];
        root = entries.length && entries.every(([path]) => path.startsWith(`${first}/`)) ? `${first}/` : '';
    }
    selection = entries
        .filter(([path]) => path.startsWith(root))
        .map(([path, file]) => [path.slice(root.length), file])
        .filter(([path]) => acceptsRetail(path) && validRetailPath(path));

    if (!selection.length) {
        if (usesCache) {
            setFolder('warn', 'noFiles');
            return false;
        }
        showManifest(null);
        setFolder('err', 'noFiles');
        setStatus('err', 'noFiles');
        setStep(steps.folder, 'error');
        setStep(steps.start, 'waiting');
        ready(false);
        return false;
    }
    usesCache = false;
    const top = new Set(selection.filter(([path]) => !path.includes('/')).map(([path]) => path.toLowerCase()));
    const bytes = selection.reduce((sum, [, file]) => sum + file.size, 0);
    showManifest(top, `${selection.length} · ${formatSize(bytes)}`);
    const subfolder = root.replace(/\/$/, '');
    const nested = key && subfolder && subfolder !== entries[0][0].split('/')[0] ? subfolder : '';
    if (!key) setFolder('warn', 'notYr');
    else if (nested) setFolder('', 'found', nested);
    else setFolder('');
    setStatus('ok', 'startReady');
    setStep(steps.folder, key ? 'done' : 'warn');
    setStep(steps.start, 'active');
    resume.hidden = true;
    ready(true);
    start.focus();
    return true;
}
const folderError = error => { folderDetail.className = 'err'; folderDetail.textContent = String(error); };



const canRemember = 'showDirectoryPicker' in window;
let remembered;
function folderStore(mode, operation) {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open('jimao-wasm-launcher', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('folders');
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            const result = operation(db.transaction('folders', mode).objectStore('folders'));
            result.transaction.oncomplete = () => { db.close(); resolve(result.result); };
            result.transaction.onerror = result.transaction.onabort = () => { db.close(); reject(result.transaction.error); };
        };
    });
}
const rememberFolder = handle => folderStore('readwrite', store => store.put(handle, 'game')).catch(() => {});
async function readDirectory(handle, prefix = `${handle.name}/`, out = []) {
    for await (const child of handle.values()) {
        if (child.kind === 'file') out.push([prefix + child.name, await child.getFile()]);
        else await readDirectory(child, `${prefix}${child.name}/`, out);
    }
    return out;
}
async function openFolder(handle) {
    setFolder('', 'reading');
    if (choose(await readDirectory(handle))) rememberFolder(handle);
}

async function dropped(items) {
    const out = [];
    async function walk(entry) {
        if (entry.isFile) {
            out.push([entry.fullPath.replace(/^\//, ''), await new Promise((resolve, reject) => entry.file(resolve, reject))]);
            return;
        }
        const reader = entry.createReader();
        for (;;) {
            const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
            if (!batch.length) break;
            for (const child of batch) await walk(child);
        }
    }
    for (const entry of items) await walk(entry);
    return out;
}




const acceptsRetail = path => RESOURCE.test(path) && !UNUSED.test(path);
const readRetailManifest = () => folderStore('readonly', store => store.get('retail-generations'));
const publishRetailManifest = manifest => folderStore('readwrite', store => store.put(manifest, 'retail-generations'));
const retailLock = (mode, operation) => navigator.locks
    ? navigator.locks.request('jimao-retail-generations', {mode}, operation)
    : operation();
async function verifyRetail(files) {
    await mount_retail(files);
    engine.verify_mounted_retail();
}

async function mountCachedRetail(root) {
    let failure;
    for await (const {files} of cachedRetail(root, await readRetailManifest(), acceptsRetail)) {
        try {
            await verifyRetail(files);
            return;
        } catch (error) {
            if (retailInUse(error)) throw error;
            failure ??= error;
        }
    }
    await mount_retail([]).catch(() => {});
    throw failure ?? new Error('No saved game files');
}

async function showCachedRetail() {
    const root = await navigator.storage.getDirectory();
    const files = await retailLock('shared', async () => {
        for await (const {files} of cachedRetail(root, await readRetailManifest(), acceptsRetail)) return files;
    });
    if (!files) return;
    usesCache = true;
    const top = new Set(files.filter(([path]) => !path.includes('/')).map(([path]) => path.toLowerCase()));
    showManifest(top, String(files.length));
    setFolder('', 'cachedReady');
    setStatus('ok', 'startReady');
    setStep(steps.folder, 'done');
    setStep(steps.start, 'active');
    ready(true);
}

async function launch() {
    document.documentElement.toggleAttribute(
        'data-jimao-touch-controls', matchMedia('(pointer: coarse)').matches,
    );


    if (fullscreen.checked && !document.fullscreenElement) {
        document.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => {});
    }
    start.disabled = true;
    pick.disabled = true;
    picker.disabled = true;
    drop.setAttribute('aria-disabled', 'true');
    try {
        try { prepare_audio(); } catch (error) { show(TEXT[lang].audioUnavailable(error)); }
        progress.hidden = false;
        const bar = progress.firstElementChild;
        const root = await navigator.storage.getDirectory();
        if (usesCache) {
            await retailLock('shared', () => mountCachedRetail(root));
        } else {
            const files = selection;
            const total = files.reduce((sum, [, file]) => sum + file.size, 0) || 1;
            let done = 0;
            await retailLock('exclusive', () => installRetail(root, {
                read: readRetailManifest,
                publish: publishRetailManifest,
                verify: verifyRetail,
                verifyBackup: verifyRetail,
                reset: () => mount_retail([]),
                prune: Boolean(navigator.locks),
            }, files, (index, path, file) => {
                setStatus('busy', 'importing', index + 1, files.length, path);
                bar.style.width = `${(100 * done / total).toFixed(1)}%`;
                done += file.size;
            }));
        }
        bar.style.width = '100%';

        await terrain_ready();
        start_game(canvas, show);
        started = true;
        launcher.classList.add('leaving');
        setTimeout(() => { if (!exiting || !replayFallback) launcher.hidden = true; }, 400);
        canvas.focus();
    } catch (error) {
        if (!usesCache) await showCachedRetail().catch(() => {});
        setStep(steps.start, 'error');
        if (retailInUse(error)) setStatus('err', 'inUse');
        else setStatus('err', 'startFailed', String(error));
        progress.hidden = true;
        pick.disabled = false;
        picker.disabled = false;
        drop.setAttribute('aria-disabled', 'false');
    }
}

try {
    await init();
    if (engine.initThreadPool) {


        workers = Math.max(1, (navigator.hardwareConcurrency ?? 2) - 1);
        await engine.initThreadPool(workers);

        const simulationThread = new URLSearchParams(location.search).get('simulation-thread');
        if (simulationThread) engine.set_simulation_thread(simulationThread);
    }
    try { await restore(); } catch (error) { storageError(error); }
    set_persistence_callbacks((path, bytes, modified) => {

        const copy = bytes.slice();
        persist(store => store.put({ path, bytes: copy, modified }));
    }, path => persist(store => store.delete(path)));
    await startReplayCapture();

    if (!isSecureContext || !globalThis.crossOriginIsolated || !navigator.gpu) {
        setStep(steps.browser, 'error');
        setStatus('err', !isSecureContext ? 'insecure' : !globalThis.crossOriginIsolated ? 'notIsolated' : 'noGpu');
    } else {
        setStep(steps.browser, 'done');
        setStep(steps.folder, 'active');
        setStatus('ok', 'browserReady');
        await showCachedRetail().catch(error => console.warn('Browser game cache unavailable', error));
        pick.disabled = false;
        picker.disabled = false;
        drop.setAttribute('aria-disabled', 'false');
        const browse = async () => {
            if (picker.disabled) return;
            if (!canRemember) { picker.click(); return; }
            let handle;
            try { handle = await showDirectoryPicker({ id: 'jimao-game', mode: 'read' }); }
            catch (error) { if (error.name !== 'AbortError') folderError(error); return; }
            try { await openFolder(handle); } catch (error) { folderError(error); }
        };
        if (canRemember) {
            folderStore('readonly', store => store.get('game')).then(handle => {
                if (!handle || selection.length || usesCache) return;
                remembered = handle;
                say(resumeLabel, 'resume', handle.name);
                resume.hidden = false;
                ready(false);
            }).catch(() => {});
        }
        resume.addEventListener('click', async () => {
            try {
                if (await remembered.queryPermission({ mode: 'read' }) !== 'granted'
                    && await remembered.requestPermission({ mode: 'read' }) !== 'granted') {
                    setFolder('warn', 'resumeDenied');
                    return;
                }
                await openFolder(remembered);
            } catch (error) {
                if (error.name !== 'NotFoundError') { folderError(error); return; }
                folderStore('readwrite', store => store.delete('game')).catch(() => {});
                resume.hidden = true;
                ready(false);
                setFolder('warn', 'resumeGone');
            }
        });
        pick.addEventListener('click', browse);
        drop.addEventListener('click', browse);
        drop.addEventListener('keydown', event => {
            if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); browse(); }
        });
        picker.addEventListener('change', () => {
            choose([...picker.files].map(file => [file.webkitRelativePath || file.name, file]));
        });

        for (const type of ['dragover', 'drop']) document.addEventListener(type, event => event.preventDefault());
        drop.addEventListener('dragover', () => drop.classList.add('over'));
        drop.addEventListener('dragleave', event => {
            if (!drop.contains(event.relatedTarget)) drop.classList.remove('over');
        });
        drop.addEventListener('drop', async event => {
            drop.classList.remove('over');
            if (picker.disabled) return;

            const list = [...event.dataTransfer.items];
            const handles = list.map(item => item.getAsFileSystemHandle?.().catch(() => null));
            const items = list.map(item => item.webkitGetAsEntry?.()).filter(Boolean);
            setFolder('', 'reading');
            try {
                if (choose(await dropped(items)) && handles.length === 1) {
                    const handle = await handles[0];
                    if (handle?.kind === 'directory') rememberFolder(handle);
                }
            } catch (error) { folderError(error); }
        });
        start.addEventListener('click', launch);
    }
} catch (error) {
    setStep(steps.browser, 'error');
    const unisolated = engine.initThreadPool && !globalThis.crossOriginIsolated;
    setStatus('err', 'engineFailed', unisolated ? TEXT[lang].notIsolated : String(error));
}
window.addEventListener('beforeunload', event => {
    if (pending || storageFailed || replayPending || replayFallback) { event.preventDefault(); event.returnValue = ''; }
});
