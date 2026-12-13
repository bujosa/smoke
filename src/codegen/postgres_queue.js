
let __pgWorkers = new Map();
let __pgDraining = false;
function __ae_queue_register(workers) {
  __pgWorkers = new Map(workers.map(w => [w.topic, w]));
}
async function __ae_queue_stats() {
  const result = await __pgQuery(`SELECT count(*) FILTER (WHERE status='pending') AS pending,
    count(*) FILTER (WHERE status='running') AS running,
    count(*) FILTER (WHERE status='dead') AS dead,
    (SELECT completed FROM "orkalio:queue_totals" WHERE id=1) AS completed FROM "orkalio:jobs"`);
  const row = result.rows[0];
  const counts = Object.fromEntries(Object.entries(row).map(([k,v]) => [k, Number(v)]));
  return { ...counts, total: Object.values(counts).reduce((a,b) => a+b,0),
    storage: "postgres", workers: [...__pgWorkers.keys()] };
}
async function __pgCount(status, topic) {
  const result = await __pgQuery(`SELECT count(*) AS n FROM "orkalio:jobs"
    WHERE status=$1 AND ($2::text IS NULL OR topic=$2)`, [status, topic || null]);
  return Number(result.rows[0].n);
}
async function __pgRunJob(job, owner) {
  let owns = true;
  const key = [job.id, owner];
  const timer = setInterval(async () => {
    try {
      const r = await __pgQuery(`UPDATE "orkalio:jobs" SET lease_until=clock_timestamp()+interval '30 seconds'
        WHERE id=$1 AND owner=$2 AND lease_until>clock_timestamp()`, key);
      if (!r.rowCount) owns = false;
    } catch { owns = false; }
  }, 10000);
  try {
    while (owns) {
      let failed;
      try { failed = (await __pgWorkers.get(job.topic).run(job.payload))?._tag === "Err"; }
      catch { failed = true; }
      if (!owns) return false;
      if (!failed) {
        const r = await __pgQuery(`WITH ack AS (
          DELETE FROM "orkalio:jobs" WHERE id=$1 AND owner=$2 AND lease_until>clock_timestamp() RETURNING id
        ) UPDATE "orkalio:queue_totals" SET completed=completed+1 WHERE id=1 AND EXISTS (SELECT FROM ack)`, key);
        return r.rowCount === 1;
      }
      const r = await __pgQuery(`UPDATE "orkalio:jobs" SET attempts=attempts+1,
        status=CASE WHEN attempts+1>=max_attempts THEN 'dead' ELSE 'running' END,
        owner=CASE WHEN attempts+1>=max_attempts THEN NULL ELSE owner END
        WHERE id=$1 AND owner=$2 AND lease_until>clock_timestamp() RETURNING status`, key);
      if (!r.rowCount) return false;
      if (r.rows[0].status === "dead") return true;
    }
    return false;
  } finally { clearInterval(timer); }
}
const queue = {
  async enqueue(topic, payload) {
    const name = String(topic || "default");
    const id = "job-" + uid();
    await __pgQuery(`INSERT INTO "orkalio:jobs"(id, topic, payload, max_attempts) VALUES ($1,$2,$3,$4)`,
      [id, name, String(payload ?? ""), __pgWorkers.get(name)?.retries ?? 3]);
    return id;
  },
  async retry(id) {
    const r = await __pgQuery(`UPDATE "orkalio:jobs" SET status='pending',attempts=0,owner=NULL,lease_until=NULL
      WHERE id=$1 AND status='dead'`, [id]);
    return r.rowCount === 1;
  },
  pending(topic) { return __pgCount("pending", topic); },
  dead_letters(topic) { return __pgCount("dead", topic); },
  async drain() {
    if (__pgDraining || !__pgWorkers.size) return 0;
    if (__pgTx.getStore()) throw new Error("Drain jobs after committing the transaction");
    __pgDraining = true;
    let processed = 0;
    try {
      const topics = [...__pgWorkers.keys()];
      for (let n = 0; n < 100; n++) {
        const owner = uid();
        const r = await __pgQuery(`WITH next_job AS (
          SELECT seq FROM "orkalio:jobs" WHERE topic=ANY($1::text[]) AND
            (status='pending' OR (status='running' AND lease_until<=clock_timestamp()))
          ORDER BY seq LIMIT 1 FOR UPDATE SKIP LOCKED
        ) UPDATE "orkalio:jobs" j SET status='running',owner=$2,lease_until=clock_timestamp()+interval '30 seconds'
          FROM next_job WHERE j.seq=next_job.seq RETURNING j.id,j.topic,j.payload`, [topics, owner]);
        if (!r.rowCount) break;
        if (await __pgRunJob(r.rows[0], owner)) processed++;
      }
      return processed;
    } finally { __pgDraining = false; }
  }
};
