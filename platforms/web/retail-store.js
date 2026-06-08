const LEGACY = 'jimao-game-files';
const GENERATIONS = 'jimao-game-generations';
const GENERATION = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;

export function validRetailPath(path) {
    return typeof path === 'string' && !/[\\:\0]/.test(path)
        && path.split('/').every(part => part && part !== '.' && part !== '..');
}

export const retailInUse = error => error?.name === 'NoModificationAllowedError'
    || String(error?.message).startsWith('in_use:');

async function handleAt(folder, path, create = false) {
    if (!validRetailPath(path)) throw new Error(`Invalid resource path: ${path}`);
    const parts = path.split('/');
    for (const part of parts.slice(0, -1)) folder = await folder.getDirectoryHandle(part, {create});
    return folder.getFileHandle(parts.at(-1), {create});
}

async function legacyEntries(folder, accepts, files = [], prefix = '') {
    for await (const handle of folder.values()) {
        const path = prefix + handle.name;
        if (handle.kind === 'directory') await legacyEntries(handle, accepts, files, `${path}/`);
        else if (accepts(path) && validRetailPath(path)) files.push([path, handle]);
    }
    return files;
}

export async function* cachedRetail(root, manifest, accepts) {
    const generations = await root.getDirectoryHandle(GENERATIONS).catch(() => null);
    for (const entry of [manifest?.active, manifest?.previous]) {
        if (!generations || !GENERATION.test(entry?.id ?? '') || !Array.isArray(entry.paths)) continue;
        try {
            const folder = await generations.getDirectoryHandle(entry.id);
            const files = await Promise.all(entry.paths.map(async path => [path, await handleAt(folder, path)]));
            if (files.length) yield {entry, files};
        } catch {
            // 손상되었거나 삭제된 세대 대신 이전 세대를 검사한다.
        }
    }
    try {
        const files = await legacyEntries(await root.getDirectoryHandle(LEGACY), accepts);
        if (files.length) yield {entry: null, files};
    } catch (error) {
        if (error.name !== 'NotFoundError') throw error;
    }
}

async function verifiedBackup(root, manifest, verify) {
    if (!manifest?.active) return undefined;
    for await (const {entry, files} of cachedRetail(root, manifest, () => false)) {
        try {
            await verify(files);
            return entry;
        } catch (error) {
            if (retailInUse(error)) throw error;
        }
    }
}

export async function installRetail(root, {read, publish, verify, verifyBackup, reset, prune}, selection, onFile) {
    const previous = await read();
    const generations = await root.getDirectoryHandle(GENERATIONS, {create: true});
    const id = crypto.randomUUID();
    const folder = await generations.getDirectoryHandle(id, {create: true});
    const files = [];
    const paths = new Set();
    let mounting = false;
    let backup;
    try {
        for (const [index, [path, file]] of selection.entries()) {
            if (paths.has(path)) throw new Error(`Duplicate resource path: ${path}`);
            paths.add(path);
            onFile(index, path, file);
            const handle = await handleAt(folder, path, true);
            await file.stream().pipeTo(await handle.createWritable());
            if ((await handle.getFile()).size !== file.size) throw new Error(`Incomplete copy: ${path}`);
            files.push([path, handle]);
        }
        mounting = true;
        backup = await verifiedBackup(root, previous, verifyBackup);
        await verify(files);
        await publish({active: {id, paths: [...paths]}, previous: backup});
    } catch (error) {
        if (mounting) await reset().catch(() => {});
        await generations.removeEntry(id, {recursive: true}).catch(() => {});
        throw error;
    }
    // 열린 읽기 핸들 또는 브라우저 종료로 지우지 못한 세대는 다음 가져오기에서 정리한다.
    if (!prune) return;
    try {
        for await (const entry of generations.values()) {
            if (entry.kind === 'directory' && GENERATION.test(entry.name)
                && entry.name !== id && entry.name !== backup?.id) {
                await generations.removeEntry(entry.name, {recursive: true}).catch(() => {});
            }
        }
    } catch {}
}
