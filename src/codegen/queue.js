// One dispatcher for the server, inline tests and edge isolates.
function __ae_memory_queue() {
  let jobs = new Map();
  let completed = 0;
  let sequence = 0;
  return {
    storage: "memory",
    reset() { jobs.clear(); completed = sequence = 0; },
    snapshot() {
      // Only enqueue and retry are synchronous. Retry replaces the record,
      // so a shallow copy is enough even for nested transactions.
      const old = new Map(jobs);
      return () => { jobs = old; };
    },
    insert(id, topic, payload, limit) {
      jobs.set(id, { seq: ++sequence, id, topic, payload, limit, attempts: 0, status: "pending" });
    },
    retry(id) {
      const job = jobs.get(id);
      if (!job || job.status !== "dead") return false;
      jobs.set(id, { ...job, status: "pending", attempts: 0 });
      return true;
    },
    count(status, topic) {
      let n = 0;
      for (const j of jobs.values()) if (j.status === status && (!topic || topic === j.topic)) n++;
      return n;
    },
    stats() {
      return { pending: this.count("pending"), running: this.count("running"), dead: this.count("dead"), completed };
    },
    *batch(workers) {
      for (const job of Array.from(jobs.values())) {
        if (job.status !== "pending" || !workers.has(job.topic)) continue;
        job.status = "running";
        yield job;
      }
    },
    fail(job) {
      if (++job.attempts < job.limit) return "retry";
      job.status = "dead";
      return "dead";
    },
    complete(job) { jobs.delete(job.id); completed++; return true; },
  };
}

let __aeQueueWorkers = new Map();
let __aeQueueRunning = false;
const __aeVolatileQueue = db.__queueStore ? null : __ae_memory_queue();
function __ae_queue_store() { return __aeVolatileQueue || db.__queueStore(); }
function __ae_queue_register(workers) {
  __aeQueueWorkers = new Map(workers.map(w => [w.topic, w]));
  if (workers.length) __ae_queue_store();
}
function __ae_queue_reset() { __aeVolatileQueue ? __aeVolatileQueue.reset() : db.__resetQueue(); }
function __ae_queue_stats() {
  // Viewing diagnostics on a service without a queue must not create tables.
  const store = __aeVolatileQueue || db.__queueStore(false);
  const { pending, running, completed, dead } = store
    ? store.stats() : { pending: 0, running: 0, completed: 0, dead: 0 };
  return {
    pending, running, completed, dead, total: pending + running + completed + dead,
    storage: store ? store.storage : db.__queueStorage, workers: Array.from(__aeQueueWorkers.keys()),
  };
}

async function __ae_run_job(store, job) {
  const worker = __aeQueueWorkers.get(job.topic);
  let owns = true;
  const timer = store.renew && setInterval(() => {
    try { owns = owns && store.renew(job); } catch (_) { owns = false; }
  }, 10000);
  try {
    while (owns) {
      let failed;
      try {
        const result = await worker.run(job.payload);
        failed = result && result._tag === "Err";
      } catch (_) {
        failed = true;
      }
      // A storage failure is not a handler failure. Leave the leased job
      // recoverable instead of rerunning effects after a failed acknowledgement.
      if (!owns) return false;
      if (!failed) return store.complete(job);
      const outcome = store.fail(job);
      if (outcome !== "retry") return outcome === "dead";
    }
    return false;
  } finally {
    if (timer) clearInterval(timer);
  }
}

const queue = {
  enqueue(topic, payload) {
    const name = String(topic || "default");
    const worker = __aeQueueWorkers.get(name);
    const id = "job-" + uid();
    __ae_queue_store().insert(id, name, String(payload ?? ""), worker ? worker.retries : 3);
    return id;
  },
  retry(id) { return __ae_queue_store().retry(String(id)); },
  pending(topic) { return __ae_queue_store().count("pending", topic); },
  dead_letters(topic) { return __ae_queue_store().count("dead", topic); },
  async drain() {
    if (__aeQueueRunning || !__aeQueueWorkers.size) return 0;
    __aeQueueRunning = true;
    let processed = 0;
    try {
      const store = __ae_queue_store();
      for (const job of store.batch(__aeQueueWorkers)) {
        if (await __ae_run_job(store, job)) processed++;
      }
      return processed;
    } finally {
      __aeQueueRunning = false;
    }
  },
};
