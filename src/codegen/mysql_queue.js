
let __myWorkers = new Map();
let __myDraining = false;
function __ae_queue_register(workers) {
  __myWorkers = new Map(workers.map(w => [w.topic, w]));
}
async function __ae_queue_stats() {
  const rows = await __myQuery(`SELECT
    SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END) AS pending,
    SUM(CASE WHEN status = 'running' THEN 1 ELSE 0 END) AS running,
    SUM(CASE WHEN status = 'dead' THEN 1 ELSE 0 END) AS dead
    FROM \`orkalio:jobs\``);
  const totals = await __myQuery("SELECT completed FROM `orkalio:queue_totals` WHERE id = 1");
  const r = rows[0] || {};
  const counts = {
    pending: Number(r.pending || 0),
    running: Number(r.running || 0),
    dead: Number(r.dead || 0),
    completed: Number(totals[0]?.completed || 0),
  };
  return { ...counts, total: counts.pending + counts.running + counts.dead + counts.completed, storage: "mysql", workers: [...__myWorkers.keys()] };
}
async function __myCount(status, topic) {
  const rows = topic
    ? await __myQuery("SELECT COUNT(*) AS n FROM `orkalio:jobs` WHERE status = ? AND topic = ?", [status, topic])
    : await __myQuery("SELECT COUNT(*) AS n FROM `orkalio:jobs` WHERE status = ?", [status]);
  return Number(rows[0]?.n || 0);
}
const queue = {
  async enqueue(topic, payload) {
    const name = String(topic || "default");
    const id = "job-" + uid();
    await __myQuery(
      "INSERT INTO `orkalio:jobs` (`id`, `topic`, `payload`, `max_attempts`) VALUES (?, ?, ?, ?)",
      [id, name, String(payload ?? ""), __myWorkers.get(name)?.retries ?? 3]
    );
    return id;
  },
  async retry(id) {
    const r = await __myQuery(
      "UPDATE `orkalio:jobs` SET status = 'pending', attempts = 0, owner = NULL, lease_until = NULL WHERE id = ? AND status = 'dead'",
      [id]
    );
    return Number(r.affectedRows || 0) === 1;
  },
  pending(topic) { return __myCount("pending", topic); },
  dead_letters(topic) { return __myCount("dead", topic); },
  async drain() {
    if (__myDraining || !__myWorkers.size) return 0;
    if (__myTx.getStore()) throw new Error("Drain jobs after committing the transaction");
    __myDraining = true;
    let processed = 0;
    try {
      const topics = [...__myWorkers.keys()];
      const ph = topics.map(() => "?").join(", ");
      for (let n = 0; n < 100; n++) {
        const owner = uid();
        const jobs = await __myQuery(
          `SELECT id, topic, payload, attempts, max_attempts FROM \`orkalio:jobs\` WHERE topic IN (${ph}) AND (status = 'pending' OR (status = 'running' AND lease_until <= NOW(3))) ORDER BY seq ASC LIMIT 1`,
          topics
        );
        if (!jobs.length) break;
        const job = jobs[0];
        const claimed = await __myQuery(
          "UPDATE `orkalio:jobs` SET status = 'running', owner = ?, lease_until = DATE_ADD(NOW(3), INTERVAL 30 SECOND) WHERE id = ? AND (status = 'pending' OR (status = 'running' AND lease_until <= NOW(3)))",
          [owner, job.id]
        );
        if (!claimed.affectedRows) continue;
        let failed = false;
        try { failed = (await __myWorkers.get(job.topic).run(job.payload))?._tag === "Err"; }
        catch { failed = true; }
        if (!failed) {
          await __myQuery("DELETE FROM `orkalio:jobs` WHERE id = ? AND owner = ?", [job.id, owner]);
          await __myQuery("UPDATE `orkalio:queue_totals` SET completed = completed + 1 WHERE id = 1");
          processed++;
        } else {
          const nextAttempts = Number(job.attempts || 0) + 1;
          const dead = nextAttempts >= Number(job.max_attempts || 3);
          await __myQuery(
            "UPDATE `orkalio:jobs` SET attempts = ?, status = ?, owner = NULL, lease_until = NULL WHERE id = ? AND owner = ?",
            [nextAttempts, dead ? "dead" : "pending", job.id, owner]
          );
          if (dead) processed++;
        }
      }
      return processed;
    } finally { __myDraining = false; }
  }
};
