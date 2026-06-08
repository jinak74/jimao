const PATH = '/jol/transport';
const HEADER_BYTES = 4;
const MAX_MESSAGE_BYTES = 256 * 1024; // jimao-jol-protocol의 메시지 한도와 일치한다.
const MAX_PENDING_WRITES = 16;
const LOAD_FAILURE_CLOSE_MS = 5000;
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

function sessionUrl(endpoint) {
    const url = new URL(endpoint);
    if (url.protocol !== 'https:' || url.username || url.password
        || url.href.includes('?') || url.href.includes('#')
        || (url.pathname !== '/' && url.pathname !== PATH)) {
        throw new Error('JOL requires an HTTPS origin or a /jol/transport endpoint');
    }
    url.pathname = PATH;
    return url.href;
}

function certificateHash(pin) {
    if (typeof pin !== 'string' || !/^[0-9a-f]{64}$/i.test(pin)) {
        throw new Error('JOL certificate fingerprint must be a SHA-256 hex string');
    }
    const bytes = new Uint8Array(32);
    for (let index = 0; index < bytes.length; index++) {
        bytes[index] = Number.parseInt(pin.slice(index * 2, index * 2 + 2), 16);
    }
    return { algorithm: 'sha-256', value: bytes };
}

export function jolLaunchOptions(search) {
    const parameters = new URLSearchParams(search);
    const endpoint = parameters.get('jol');
    if (!endpoint || ['jol', 'room', 'name', 'cert'].some(key => parameters.getAll(key).length > 1)) {
        return null;
    }
    const room = parameters.get('room');
    const name = parameters.get('name')?.trim();
    const cert = parameters.get('cert');
    if (!room || !/^[0-9]{1,20}$/.test(room) || BigInt(room) === 0n
        || BigInt(room) > 0xffffffffffffffffn || !name) {
        return null;
    }
    try {
        if (cert !== null) certificateHash(cert);
        return JSON.stringify({ url: sessionUrl(endpoint), room, name, cert });
    } catch {
        return null;
    }
}

class FramedStream {
    #reader;
    #writer;
    #chunk = new Uint8Array();
    #offset = 0;
    #reading = false;
    #queuedWrites = 0;
    #failed = false;
    #closed = false;

    constructor(stream) {
        this.#reader = stream.readable.getReader();
        this.#writer = stream.writable.getWriter();
    }

    async #readInto(buffer, allowEof = false) {
        let written = 0;
        while (written < buffer.length) {
            if (this.#offset === this.#chunk.length) {
                const { value, done } = await this.#reader.read();
                if (done) {
                    if (allowEof && written === 0) return false;
                    throw new Error('Truncated JOL message');
                }
                this.#chunk = value;
                this.#offset = 0;
            }
            const length = Math.min(buffer.length - written, this.#chunk.length - this.#offset);
            buffer.set(this.#chunk.subarray(this.#offset, this.#offset + length), written);
            written += length;
            this.#offset += length;
        }
        return true;
    }

    async read() {
        if (this.#failed) throw new Error('JOL stream failed');
        if (this.#closed) return null;
        if (this.#reading) throw new Error('A JOL read is already in progress');
        this.#reading = true;
        try {
            const header = new Uint8Array(HEADER_BYTES);
            if (!await this.#readInto(header, true)) return null;
            const length = new DataView(header.buffer).getUint32(0);
            if (!length || length > MAX_MESSAGE_BYTES) throw new Error('Invalid JOL message length');
            const payload = new Uint8Array(length);
            await this.#readInto(payload);
            return decoder.decode(payload);
        } catch (error) {
            this.#failed = true;
            throw error;
        } finally {
            this.#reading = false;
        }
    }

    async send(text) {
        if (this.#closed || this.#failed) throw new Error('JOL stream is closed');
        if (typeof text !== 'string') throw new TypeError('JOL messages must be JSON text');
        // JSON을 자바스크립트 숫자로 바꾸지 않아 서버의 64비트 식별자를 그대로 전달한다.
        if (!text.length || text.length > MAX_MESSAGE_BYTES) throw new Error('Invalid JOL message length');
        const payload = encoder.encode(text);
        if (payload.length > MAX_MESSAGE_BYTES) throw new Error('Invalid JOL message length');
        if (this.#queuedWrites >= MAX_PENDING_WRITES) throw new Error('JOL stream write queue is full');
        const message = new Uint8Array(HEADER_BYTES + payload.length);
        new DataView(message.buffer).setUint32(0, payload.length);
        message.set(payload, HEADER_BYTES);
        this.#queuedWrites++;
        try {
            await this.#writer.write(message);
        } catch (error) {
            this.#failed = true;
            throw error;
        } finally {
            this.#queuedWrites--;
        }
    }

    async close() {
        if (this.#closed) return;
        this.#closed = true;
        await Promise.allSettled([this.#reader.cancel(), this.#writer.close()]);
    }
}

export async function connectJol(endpoint, certificateSha256 = null, signal = null) {
    if (signal?.aborted) throw new Error('JOL connection canceled');
    if (typeof globalThis.WebTransport !== 'function') {
        throw new Error('This browser does not support JOL WebTransport');
    }
    // UDP가 없는 세션은 허용하지 않는다. JOL 메시지는 신뢰성 있는 스트림으로만 보낸다.
    const options = { requireUnreliable: true, allowPooling: false };
    if (certificateSha256 !== null) options.serverCertificateHashes = [certificateHash(certificateSha256)];
    const transport = new globalThis.WebTransport(sessionUrl(endpoint), options);
    let closed = false;
    let loadFailureClose;
    const detach = () => {
        closed = true;
        clearTimeout(loadFailureClose);
        signal?.removeEventListener('abort', close);
    };
    const close = () => {
        if (closed) return;
        detach();
        transport.close();
    };
    signal?.addEventListener('abort', close, { once: true });
    transport.closed.then(detach, detach);
    try {
        if (signal?.aborted) throw new Error('JOL connection canceled');
        await transport.ready;
        if (signal?.aborted) throw new Error('JOL connection canceled');
        if (transport.reliability === 'reliable-only') {
            throw new Error('JOL requires WebTransport over HTTP/3');
        }
        const control = new FramedStream(await transport.createBidirectionalStream());
        if (signal?.aborted) throw new Error('JOL connection canceled');
        const incoming = transport.incomingBidirectionalStreams.getReader();
        let accepting = false;
        return Object.freeze({
            sendControl: text => control.send(text),
            readControl: () => control.read(),
            async acceptGame() {
                if (accepting) throw new Error('A JOL game stream is already being accepted');
                accepting = true;
                try {
                    const { value, done } = await incoming.read();
                    if (done) throw new Error('JOL session closed before opening a game stream');
                    const game = new FramedStream(value);
                    return Object.freeze({
                        send: text => game.send(text),
                        read: () => game.read(),
                        close: () => game.close(),
                    });
                } finally {
                    accepting = false;
                }
            },
            closed: transport.closed,
            closeAfterLoadFailure(write) {
                if (closed || loadFailureClose !== undefined) return;
                // 로딩에 실패해 화면을 닫아도 서버가 통지를 받을 시간을 준다.
                loadFailureClose = setTimeout(close, LOAD_FAILURE_CLOSE_MS);
                Promise.resolve(write).catch(close);
            },
            close,
        });
    } catch (error) {
        close();
        throw error;
    }
}
