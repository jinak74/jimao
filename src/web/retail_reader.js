













const IDLE = 0;
const READ = 1;
const CLOSE = 2;
const DONE = 3;
const FAILED = 4;
const CLOSED = 5;
const CONTROL_BYTES = 24;

const DATA_BYTES = 4 << 20;


const TIMEOUT_MS = 5000;



const WORKER = `
const READ = ${READ}, CLOSE = ${CLOSE}, DONE = ${DONE}, FAILED = ${FAILED}, CLOSED = ${CLOSED};
const describe = (error) => String(error?.name ?? 'Error') + ': ' + String(error?.message ?? error);
// A file's handle from its path in the origin private file system.
const open = async (path) => {
  let directory = await navigator.storage.getDirectory();
  for (const part of path.slice(0, -1)) directory = await directory.getDirectoryHandle(part);
  return directory.getFileHandle(path[path.length - 1]);
};
onmessage = async ({ data: { paths, control, data } }) => {
  const state = new Int32Array(control, 0, 4);
  const offset = new Float64Array(control, 16, 1);
  const bytes = new Uint8Array(data);
  const handles = [];
  try {
    for (const path of paths) handles.push(await (await open(path)).createSyncAccessHandle());
  } catch (error) {
    for (const handle of handles) try { handle.close(); } catch {}
    postMessage({ failed: { name: error?.name ?? 'Error', message: String(error?.message ?? error), file: paths[handles.length]?.join('/') ?? '' } });
    return;
  }
  postMessage({ sizes: handles.map((handle) => handle.getSize()) });
  // From here the page speaks through the control block only: this loop
  // never returns to the event loop.
  let staging = null;
  for (;;) {
    const seen = Atomics.load(state, 0);
    if (seen !== READ && seen !== CLOSE) {
      Atomics.wait(state, 0, seen);
      continue;
    }
    if (seen === CLOSE) {
      for (const handle of handles) try { handle.close(); } catch {}
      Atomics.store(state, 0, CLOSED);
      close();
      return;
    }
    try {
      const handle = handles[state[1]];
      if (!handle) throw new Error('no file ' + state[1]);
      const length = state[2];
      const at = offset[0];
      let done = 0;
      while (done < length) {
        let read;
        if (staging) {
          read = handle.read(staging.subarray(done, length), { at: at + done });
          bytes.set(staging.subarray(done, done + read), done);
        } else {
          try {
            read = handle.read(bytes.subarray(done, length), { at: at + done });
          } catch (error) {
            // A browser whose read() takes no shared view reads here first.
            if (error?.name !== 'TypeError') throw error;
            staging = new Uint8Array(bytes.length);
            continue;
          }
        }
        if (!(read > 0)) throw new Error('the file ends at ' + (at + done));
        done += read;
      }
      Atomics.store(state, 0, DONE);
    } catch (error) {
      // A failed read answers with its message; the loop goes on.
      const message = new TextEncoder().encode(describe(error)).subarray(0, 1024);
      bytes.set(message);
      state[3] = message.length;
      Atomics.store(state, 0, FAILED);
    }
  }
};
`;

let reader = null;

let mounts = Promise.resolve();





function stopReader() {
  const current = reader;
  reader = null;
  if (!current) return null;
  if (current.broken || Atomics.load(current.state, 0) === READ) {
    current.worker.terminate();
    return null;
  }
  Atomics.store(current.state, 0, CLOSE);
  Atomics.notify(current.state, 0);
  return current;
}

function closeReader() {
  const current = stopReader();
  if (!current) return Promise.resolve();
  return new Promise((resolve) => {
    const started = performance.now();
    const poll = () => {
      if (Atomics.load(current.state, 0) === CLOSED || performance.now() - started > TIMEOUT_MS) {
        current.worker.terminate();
        resolve();
      } else setTimeout(poll, 5);
    };
    poll();
  });
}

async function mount(files, first) {
  await closeReader();
  if (!files.length) return [];
  if (typeof SharedArrayBuffer === 'undefined') {
    throw new Error('Reading the game files needs a cross-origin isolated page (SharedArrayBuffer)');
  }


  const root = await navigator.storage.getDirectory();
  const paths = [];
  for (const file of files) {
    const path = await root.resolve(file);
    if (!path?.length) throw new Error(`${file.name} is not in the page's origin private file system`);
    paths.push(path);
  }
  const control = new SharedArrayBuffer(CONTROL_BYTES);
  const data = new SharedArrayBuffer(DATA_BYTES);
  const url = URL.createObjectURL(new Blob([WORKER], { type: 'text/javascript' }));
  let worker;
  let answer;
  try {
    worker = new Worker(url, { name: 'jimao game files' });
    answer = await new Promise((resolve, reject) => {
      worker.onmessage = ({ data: message }) => resolve(message);
      worker.onerror = (event) => {
        event.preventDefault?.();
        reject(new Error(`The game file reader did not start: ${event.message || 'worker error'}`));
      };
      worker.postMessage({ paths, control, data });
    });
  } catch (error) {
    worker?.terminate();
    throw error;
  } finally {
    URL.revokeObjectURL(url);
  }
  worker.onmessage = null;
  if (answer.failed) {
    worker.terminate();
    const { name, message, file } = answer.failed;

    if (name === 'NoModificationAllowedError') throw new Error(`in_use: ${file} is open in another page (${message})`);
    throw new DOMException(message, name);
  }
  reader = {
    worker,
    state: new Int32Array(control, 0, 4),
    offset: new Float64Array(control, 16, 1),
    bytes: new Uint8Array(data),
    first,
    count: files.length,
    broken: null,
  };
  return answer.sizes;
}



export function jimMountRetail(files, first) {
  const run = () => mount([...files], first);
  const result = mounts.then(run, run);
  mounts = result.catch(() => {});
  return result;
}


export function jimReadRetail(id, at, into) {
  const current = reader;
  if (!current) throw new Error('No game files are open on this thread');
  if (current.broken) throw new Error(current.broken);
  const index = id - current.first;
  if (!(index >= 0 && index < current.count)) throw new Error('The file was closed by a later mount');
  const { state, offset, bytes } = current;
  for (let done = 0; done < into.length;) {
    const length = Math.min(into.length - done, bytes.length);
    state[1] = index;
    state[2] = length;
    offset[0] = at + done;
    Atomics.store(state, 0, READ);
    Atomics.notify(state, 0);
    const started = performance.now();
    let seen;
    while ((seen = Atomics.load(state, 0)) === READ) {
      if (performance.now() - started > TIMEOUT_MS) {
        current.broken = `The game file reader stopped answering (${length} bytes waited ${TIMEOUT_MS} ms)`;
        throw new Error(current.broken);
      }
    }
    if (seen === FAILED) {

      const message = new TextDecoder().decode(bytes.slice(0, state[3]));
      Atomics.store(state, 0, IDLE);
      throw new Error(message);
    }
    if (seen !== DONE) throw new Error('The game files were closed');
    into.set(bytes.subarray(0, length), done);
    Atomics.store(state, 0, IDLE);
    done += length;
  }
}



if (typeof window !== 'undefined') window.addEventListener('pagehide', () => stopReader());
