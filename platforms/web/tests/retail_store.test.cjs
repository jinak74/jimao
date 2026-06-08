const assert = require('node:assert/strict');
const {webcrypto} = require('node:crypto');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const {test} = require('node:test');

globalThis.crypto ??= webcrypto;
const moduleSource = readFileSync(resolve(__dirname, '../retail-store.js'));
const storeModule = import(`data:text/javascript;base64,${moduleSource.toString('base64')}`);

class Folder {
    kind = 'directory';
    entries = new Map();
    constructor(name = '/') { this.name = name; }
    async getDirectoryHandle(name, {create = false} = {}) {
        if (create && !this.entries.has(name)) this.entries.set(name, new Folder(name));
        const folder = this.entries.get(name);
        if (folder?.kind !== 'directory') throw new DOMException(name, 'NotFoundError');
        return folder;
    }
    async getFileHandle(name, {create = false} = {}) {
        if (create && !this.entries.has(name)) {
            let bytes = new Blob();
            this.entries.set(name, {
                name, kind: 'file',
                getFile: async () => bytes,
                createWritable: async () => {
                    const chunks = [];
                    return new WritableStream({write(chunk) { chunks.push(chunk); }, close() { bytes = new Blob(chunks); }});
                },
            });
        }
        const file = this.entries.get(name);
        if (file?.kind !== 'file') throw new DOMException(name, 'NotFoundError');
        return file;
    }
    async *values() { yield* this.entries.values(); }
    async removeEntry(name) { this.entries.delete(name); }
}

async function fixture() {
    const {cachedRetail, installRetail, validRetailPath} = await storeModule;
    const root = new Folder();
    let manifest;
    let mounted;
    let reset = 0;
    const install = (files, overrides = {}) => installRetail(root, {
        read: async () => manifest,
        verify: async entries => {
            mounted = [];
            for (const [path, handle] of entries) mounted.push([path, await (await handle.getFile()).text()]);
        },
        publish: async value => { manifest = value; },
        verifyBackup: async entries => {
            if (await (await entries[0][1].getFile()).text() === 'corrupt') throw new Error('archive is corrupt');
        },
        reset: async () => { reset++; mounted = undefined; },
        prune: true,
        ...overrides,
    }, files, () => {});
    const cached = async () => {
        const sets = [];
        for await (const {files: entries} of cachedRetail(root, manifest, file => file.endsWith('.mix'))) {
            const files = [];
            for (const [path, handle] of entries) files.push([path, await (await handle.getFile()).text()]);
            sets.push(files);
        }
        return sets;
    };
    return {root, install, cached, validRetailPath, get manifest() { return manifest; },
        get mounted() { return mounted; }, get reset() { return reset; }};
}

const game = data => [['ra2md.mix', new Blob([data])], ['Maps/start.map', new Blob(['local map'])]];

test('makes a staged generation visible only after the copied files verify', async () => {
    const f = await fixture();
    await f.install(game('first'));
    const previous = f.manifest.active;
    await f.install(game('second'), {verify: async entries => {
        assert.equal(await (await entries[0][1].getFile()).text(), 'second');
        assert.equal((await f.cached())[0][0][1], 'first');
    }});
    assert.deepEqual(f.manifest.previous, previous);
    assert.deepEqual(await f.cached(), [
        [['ra2md.mix', 'second'], ['Maps/start.map', 'local map']],
        [['ra2md.mix', 'first'], ['Maps/start.map', 'local map']],
    ]);
});

test('interrupted copies, failed checks and failed publication keep the previous active files', async () => {
    const f = await fixture();
    await f.install(game('first'));
    const first = f.manifest;
    const interrupted = {size: 1, stream: () => new ReadableStream({start: stream => stream.error(new Error('interrupted'))})};
    await assert.rejects(f.install([...game('bad'), ['other.mix', interrupted]]), /interrupted/);
    await assert.rejects(f.install(game('bad'), {verify: () => { throw new Error('invalid archive'); }}), /invalid archive/);
    await assert.rejects(f.install(game('bad'), {publish: async () => { throw new Error('transaction aborted'); }}), /transaction aborted/);
    assert.equal(f.reset, 2);
    assert.equal(f.manifest, first);
    assert.equal((await f.cached())[0][0][1], 'first');
    const generations = await f.root.getDirectoryHandle('jimao-game-generations');
    assert.deepEqual([...generations.entries.keys()], [first.active.id]);
});

test('an abandoned generation is ignored, missing active data falls back and the old layout remains readable', async () => {
    const f = await fixture();
    const old = await f.root.getDirectoryHandle('jimao-game-files', {create: true});
    const legacy = await old.getFileHandle('ra2md.mix', {create: true});
    await new Blob(['legacy']).stream().pipeTo(await legacy.createWritable());
    assert.deepEqual(await f.cached(), [[['ra2md.mix', 'legacy']]]);
    await f.install(game('first'));
    const orphan = '00000000-0000-0000-0000-000000000001';
    const generations = await f.root.getDirectoryHandle('jimao-game-generations');
    await generations.getDirectoryHandle(orphan, {create: true});
    assert.equal((await f.cached()).length, 2);
    await f.install(game('second'));
    assert.equal(generations.entries.has(orphan), false);
    const active = await generations.getDirectoryHandle(f.manifest.active.id);
    await active.removeEntry('ra2md.mix');
    assert.deepEqual(await f.cached(), [
        [['ra2md.mix', 'first'], ['Maps/start.map', 'local map']],
        [['ra2md.mix', 'legacy']],
    ]);
    for (const path of ['', '/absolute', '..', 'Data/../file.mix', 'Maps\\test.mix']) {
        assert.equal(f.validRetailPath(path), false);
    }
});

test('a new import retains the last verified generation when the active archive is corrupted', async () => {
    const f = await fixture();
    await f.install(game('first'));
    const first = f.manifest.active;
    await f.install(game('second'));
    const generations = await f.root.getDirectoryHandle('jimao-game-generations');
    const second = await generations.getDirectoryHandle(f.manifest.active.id);
    const archive = await second.getFileHandle('ra2md.mix');
    await new Blob(['corrupt']).stream().pipeTo(await archive.createWritable());
    await f.install(game('third'));
    assert.deepEqual(f.manifest.previous, first);
    assert.equal((await f.cached())[1][0][1], 'first');
});
