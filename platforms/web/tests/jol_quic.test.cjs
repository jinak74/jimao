const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');

const source = fs.readFileSync(path.join(__dirname, '..', 'jol-quic.js'));
const moduleUrl = 'data:text/javascript;base64,' + source.toString('base64');
const adapter = import(moduleUrl);

test('requires an explicit join URL and retains the room id as text', async () => {
    const { jolLaunchOptions } = await adapter;
    const parameters = new URLSearchParams({
        jol: 'https://example.test',
        room: '18446744073709551615',
        name: '  지휘관  ',
    });
    assert.equal(jolLaunchOptions('?room=1&name=Offline'), null);
    assert.deepEqual(JSON.parse(jolLaunchOptions(parameters)), {
        url: 'https://example.test/jol/transport',
        room: '18446744073709551615',
        name: '지휘관',
        cert: null,
    });
    parameters.set('room', '18446744073709551616');
    assert.equal(jolLaunchOptions(parameters), null);
    parameters.set('room', '1');
    parameters.append('jol', 'https://other.test');
    assert.equal(jolLaunchOptions(parameters), null);
});

function frame(text) {
    const payload = Buffer.from(text);
    const header = Buffer.alloc(4);
    header.writeUInt32BE(payload.length);
    return Buffer.concat([header, payload]);
}

function stream(chunks) {
    const sent = [];
    return {
        sent,
        readable: new ReadableStream({
            start(controller) {
                for (const chunk of chunks) controller.enqueue(chunk);
                controller.close();
            },
        }),
        writable: new WritableStream({
            write(message) { sent.push(Buffer.from(message)); },
        }),
    };
}

function withTransport(context, control, games, reliability = 'supports-unreliable') {
    const original = globalThis.WebTransport;
    const opened = [];
    globalThis.WebTransport = class {
        constructor(url, options) {
            opened.push(this);
            Object.assign(this, { url, options, reliability, controlStreams: 0, closeCalls: 0 });
            this.ready = Promise.resolve();
            this.closed = new Promise(resolve => { this.markClosed = resolve; });
            this.incomingBidirectionalStreams = games instanceof ReadableStream ? games : new ReadableStream({
                start(controller) {
                    for (const game of games) controller.enqueue(game);
                    controller.close();
                },
            });
        }

        async createBidirectionalStream() {
            this.controlStreams++;
            return typeof control === 'function' ? control() : control;
        }

        close() {
            this.closeCalls++;
            this.markClosed();
        }
    };
    context.after(() => {
        if (original === undefined) {
            delete globalThis.WebTransport;
        } else {
            globalThis.WebTransport = original;
        }
    });
    return opened;
}

test('keeps control and game frame streams separate and preserves 64-bit JSON IDs', async context => {
    const { connectJol } = await adapter;
    const welcome = '{"message":"hello","player_id":18446744073709551615}';
    const room = '{"message":"room","name":"지휘관"}';
    const controlFrames = Buffer.concat([frame(welcome), frame(room)]);
    const control = stream([
        controlFrames.subarray(0, 2),
        controlFrames.subarray(2, 11),
        controlFrames.subarray(11, -2),
        controlFrames.subarray(-2),
    ]);
    const gameplay = stream([frame('{"message":"frame","tick":17}')]);
    const opened = withTransport(context, control, [gameplay]);
    const session = await connectJol('https://127.0.0.1:45000', 'ab'.repeat(32));
    const transport = opened[0];
    assert.equal(transport.url, 'https://127.0.0.1:45000/jol/transport');
    assert.equal(transport.options.requireUnreliable, true);
    assert.equal(transport.options.allowPooling, false);
    assert.deepEqual(transport.options.serverCertificateHashes, [
        { algorithm: 'sha-256', value: Uint8Array.from(new Array(32).fill(0xab)) },
    ]);
    assert.equal(transport.controlStreams, 1);
    await session.sendControl('{"message":"hello","version":1,"name":"Commander"}');
    assert.deepEqual(control.sent, [frame('{"message":"hello","version":1,"name":"Commander"}')]);
    assert.equal(await session.readControl(), welcome);
    assert.equal(await session.readControl(), room);
    assert.equal(await session.readControl(), null);

    const game = await session.acceptGame();
    await game.send('{"message":"input","tick":22,"commands":[]}');
    assert.deepEqual(gameplay.sent, [frame('{"message":"input","tick":22,"commands":[]}')]);
    assert.equal(await game.read(), '{"message":"frame","tick":17}');
    assert.equal(await game.read(), null);
    await game.close();
    session.close();
    await session.closed;
    assert.equal(transport.closeCalls, 1);
});

test('rejects partial, oversized and invalid UTF-8 frames', async context => {
    const { connectJol } = await adapter;
    const tests = [
        [Buffer.from([0, 0]), /Truncated/],
        [Buffer.from([0, 0, 0, 2, 1]), /Truncated/],
        [Buffer.alloc(4), /length/],
        [Buffer.from([0, 4, 0, 1]), /length/],
        [Buffer.from([0, 0, 0, 1, 0xff]), /UTF-8|encoded data/i],
    ];
    for (const [bytes, expected] of tests) {
        const control = stream([bytes]);
        await context.test(expected.toString(), async subtest => {
            withTransport(subtest, control, []);
            const session = await connectJol('https://example.test/jol/transport');
            await assert.rejects(session.readControl(), expected);
            await assert.rejects(session.readControl(), /stream failed/);
            session.close();
        });
    }
});

test('rejects non-HTTPS URLs, invalid pins and reported HTTP/2 downgrade', async context => {
    const { connectJol } = await adapter;
    const opened = withTransport(context, stream([]), [], 'reliable-only');
    await assert.rejects(connectJol('http://example.test'), /HTTPS/);
    await assert.rejects(connectJol('https://example.test/jol/transport?'), /endpoint/);
    await assert.rejects(connectJol('https://example.test/other'), /endpoint/);
    await assert.rejects(connectJol('https://example.test', 'invalid'), /fingerprint/);
    assert.equal(opened.length, 0);
    await assert.rejects(connectJol('https://example.test'), /HTTP\/3/);
    assert.equal(opened[0].controlStreams, 0);
    assert.equal(opened[0].closeCalls, 1);
});

test('canceling during browser connection closes transport before opening the control stream', async context => {
    const { connectJol } = await adapter;
    const opened = withTransport(context, stream([]), []);
    const cancel = new AbortController();
    const connecting = connectJol('https://example.test', null, cancel.signal);
    cancel.abort();
    await assert.rejects(connecting, /canceled/);
    assert.equal(opened[0].controlStreams, 0);
    assert.equal(opened[0].closeCalls, 1);

    await assert.rejects(connectJol('https://example.test', null, cancel.signal), /canceled/);
    assert.equal(opened.length, 1);
});

test('canceling a joined browser transport closes its control session without affecting a new attempt', async context => {
    const { connectJol } = await adapter;
    const opened = withTransport(context, () => stream([]), []);
    const cancel = new AbortController();
    const session = await connectJol('https://example.test', null, cancel.signal);
    const newSession = await connectJol('https://example.test', null, new AbortController().signal);
    cancel.abort();
    await session.closed;
    session.close();
    assert.equal(opened[0].controlStreams, 1);
    assert.equal(opened[0].closeCalls, 1);
    assert.equal(opened[1].closeCalls, 0);
    newSession.close();
    await newSession.closed;
});

test('reads a start abort while the game stream is still pending', async context => {
    const { connectJol } = await adapter;
    const aborted = '{"message":"start_aborted","room":1,"attempt":2,"reason":"unavailable"}';
    let incoming;
    const games = new ReadableStream({ start(controller) { incoming = controller; } });
    withTransport(context, stream([frame(aborted)]), games);
    const session = await connectJol('https://example.test');
    const opening = session.acceptGame();
    await assert.rejects(session.acceptGame(), /already being accepted/);
    assert.equal(await session.readControl(), aborted);
    const interrupted = assert.rejects(opening, /closed before opening/);
    incoming.close();
    await interrupted;
    session.close();
});

test('keeps the session open long enough to write a loading failure', async context => {
    const { connectJol } = await adapter;
    context.mock.timers.enable({ apis: ['setTimeout'] });
    const gameStream = stream([]);
    const opened = withTransport(context, stream([]), [gameStream]);
    const session = await connectJol('https://example.test');
    const game = await session.acceptGame();
    const failed = '{"message":"load_failed"}';
    const write = game.send(failed);
    session.closeAfterLoadFailure(write);
    assert.equal(opened[0].closeCalls, 0);
    await write;
    assert.deepEqual(gameStream.sent, [frame(failed)]);
    context.mock.timers.tick(4999);
    assert.equal(opened[0].closeCalls, 0);
    context.mock.timers.tick(1);
    await session.closed;
    assert.equal(opened[0].closeCalls, 1);
});
