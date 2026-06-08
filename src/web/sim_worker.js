




const START = 'jimao-simulation-worker';



if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  self.addEventListener('message', async function start({ data }) {
    if (data?.type !== START) return;
    self.removeEventListener('message', start);
    const engine = await import(data.engine);
    const exports = await engine.default({ module_or_path: data.module, memory: data.memory, thread_stack_size: data.stackSize });
    postMessage({ type: `${START}-ready` });
    try {
      engine.wbg_jimao_simulation_worker(data.work);
    } catch (error) {


      postMessage({ type: `${START}-failed`, error: String(error) });
      return;
    }

    exports.__wbindgen_thread_destroy?.();
    close();
  });
}


let simulationWorker;

export function startSimulationWorker(module, memory, engine, work, stackSize, failed) {
  fetch(import.meta.url).then((response) => response.blob()).then((script) => {
    const url = URL.createObjectURL(script);
    simulationWorker = new Worker(url, { type: 'module', name: 'simulation' });
    simulationWorker.addEventListener('message', ({ data }) => {
      if (data?.type === `${START}-ready`) URL.revokeObjectURL(url);
      if (data?.type === `${START}-failed`) failed(data.error);
    });
    simulationWorker.addEventListener('error', (event) => {
      URL.revokeObjectURL(url);
      console.error(`Simulation worker: ${event.message || 'failed to start'}`);
    });
    simulationWorker.postMessage({ type: START, module, memory, engine, work, stackSize });
  }).catch((error) => console.error(`Simulation worker: ${error}`));
}
