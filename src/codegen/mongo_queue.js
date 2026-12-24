
let __mongoWorkers = new Map();
let __mongoDraining = false;
function __ae_queue_register(workers) {
  __mongoWorkers = new Map(workers.map(w => [w.topic, w]));
}
async function __ae_queue_stats() {
  const coll = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined).collection("onza_jobs");
  const totals = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined).collection("onza_queue_totals");
  const [pending, running, dead, tot] = await Promise.all([
    coll.countDocuments({ status: "pending" }),
    coll.countDocuments({ status: "running" }),
    coll.countDocuments({ status: "dead" }),
    totals.findOne({ _id: 1 }),
  ]);
  const completed = Number(tot?.completed || 0);
  return { pending, running, dead, completed, total: pending + running + dead + completed, storage: "mongodb", workers: [...__mongoWorkers.keys()] };
}
async function __mongoCount(status, topic) {
  const coll = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined).collection("onza_jobs");
  return coll.countDocuments(topic ? { status, topic } : { status });
}
const queue = {
  async enqueue(topic, payload) {
    const name = String(topic || "default");
    const id = "job-" + uid();
    const coll = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined).collection("onza_jobs");
    await coll.insertOne({
      _id: id,
      topic: name,
      payload: String(payload ?? ""),
      status: "pending",
      attempts: 0,
      max_attempts: __mongoWorkers.get(name)?.retries ?? 3,
      owner: null,
      lease_until: null,
      created_at: Date.now(),
    });
    return id;
  },
  async retry(id) {
    const coll = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined).collection("onza_jobs");
    const r = await coll.updateOne(
      { _id: id, status: "dead" },
      { $set: { status: "pending", attempts: 0, owner: null, lease_until: null } }
    );
    return r.modifiedCount === 1;
  },
  pending(topic) { return __mongoCount("pending", topic); },
  dead_letters(topic) { return __mongoCount("dead", topic); },
  async drain() {
    if (__mongoDraining || !__mongoWorkers.size) return 0;
    __mongoDraining = true;
    let processed = 0;
    try {
      const mdb = __mongoClient.db(process.env.SMOKE_MONGO_DB || process.env.ONZA_MONGO_DB || process.env.ORKALIO_MONGO_DB || undefined);
      const coll = mdb.collection("onza_jobs");
      const totals = mdb.collection("onza_queue_totals");
      const topics = [...__mongoWorkers.keys()];
      for (let n = 0; n < 100; n++) {
        const now = Date.now();
        const owner = uid();
        const res = await coll.findOneAndUpdate(
          { topic: { $in: topics }, $or: [{ status: "pending" }, { status: "running", lease_until: { $lte: now } }] },
          { $set: { status: "running", owner, lease_until: now + 30000 } },
          { sort: { created_at: 1 }, returnDocument: "after" }
        );
        const job = res?.value ?? (res?._id ? res : null);
        if (!job) break;
        let failed = false;
        try { failed = (await __mongoWorkers.get(job.topic).run(job.payload))?._tag === "Err"; }
        catch { failed = true; }
        if (!failed) {
          await coll.deleteOne({ _id: job._id, owner });
          await totals.updateOne({ _id: 1 }, { $inc: { completed: 1 } }, { upsert: true });
          processed++;
        } else {
          const nextAttempts = Number(job.attempts || 0) + 1;
          const dead = nextAttempts >= Number(job.max_attempts || 3);
          await coll.updateOne(
            { _id: job._id, owner },
            { $set: { attempts: nextAttempts, status: dead ? "dead" : "pending", owner: null, lease_until: null } }
          );
          if (dead) processed++;
        }
      }
      return processed;
    } finally { __mongoDraining = false; }
  }
};
