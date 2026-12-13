// This runs on the model connection so that jobs participate in the caller's
// transaction and savepoints. A colon cannot occur in an Orkalio model name.
function __ae_sqlite_queue(conn, prep, persistent) {
  conn.exec(`
    CREATE TABLE IF NOT EXISTS "orkalio:jobs" (
      seq INTEGER PRIMARY KEY AUTOINCREMENT,
      id TEXT NOT NULL UNIQUE, topic TEXT NOT NULL, payload TEXT NOT NULL,
      status TEXT NOT NULL DEFAULT 'pending',
      attempts INTEGER NOT NULL DEFAULT 0, max_attempts INTEGER NOT NULL,
      owner TEXT, lease_until INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX IF NOT EXISTS "orkalio:runnable" ON "orkalio:jobs"(seq) WHERE status != 'dead';
    CREATE TABLE IF NOT EXISTS "orkalio:queue_totals" (
      id INTEGER PRIMARY KEY, completed INTEGER NOT NULL DEFAULT 0
    );
    INSERT OR IGNORE INTO "orkalio:queue_totals"(id) VALUES(1);
  `);
  const deadline = () => Date.now() + 30000;
  const changed = result => Number(result.changes) === 1;
  return {
    storage: persistent ? "sqlite" : "memory",
    reset() {
      conn.exec('DELETE FROM "orkalio:jobs"; UPDATE "orkalio:queue_totals" SET completed=0 WHERE id=1;');
    },
    insert(id, topic, payload, limit) {
      prep('INSERT INTO "orkalio:jobs"(id,topic,payload,max_attempts) VALUES(?,?,?,?)').run(id, topic, payload, limit);
    },
    retry(id) {
      return changed(prep(`UPDATE "orkalio:jobs" SET status='pending', attempts=0, owner=NULL, lease_until=0
        WHERE id=? AND status='dead'`).run(id));
    },
    count(status, topic) {
      const sql = 'SELECT count(*) AS n FROM "orkalio:jobs" WHERE status=?';
      const row = topic ? prep(sql + ' AND topic=?').get(status, topic) : prep(sql).get(status);
      return Number(row.n);
    },
    stats() {
      const row = prep(`SELECT count(*) FILTER (WHERE status='pending') AS pending,
        count(*) FILTER (WHERE status='running') AS running,
        count(*) FILTER (WHERE status='dead') AS dead,
        (SELECT completed FROM "orkalio:queue_totals" WHERE id=1) AS completed FROM "orkalio:jobs"`).get();
      return row;
    },
    *batch(workers) {
      // Do not hold a transaction across user code. Snapshot the upper bound
      // so workers that enqueue more work cannot monopolize this drain.
      const topics = Array.from(workers.keys());
      const end = prep(`SELECT MAX(seq) AS seq FROM "orkalio:jobs" WHERE status != 'dead'`).get().seq;
      if (!end) return;
      const next = prep(`SELECT seq,id,topic,payload FROM "orkalio:jobs"
        WHERE status != 'dead' AND seq > ? AND seq <= ? AND lease_until <= ?
        AND topic IN (${topics.map(() => "?").join(",")}) ORDER BY seq LIMIT 1`);
      let cursor = 0;
      while (cursor < end) {
        const now = Date.now();
        const row = next.get(cursor, end, now, ...topics);
        if (!row) break;
        cursor = row.seq;
        const owner = uid();
        const claim = prep(`UPDATE "orkalio:jobs" SET status='running', owner=?, lease_until=?
          WHERE seq=? AND status != 'dead' AND lease_until <= ?`).run(owner, deadline(), cursor, now);
        if (changed(claim)) yield { ...row, owner };
      }
    },
    renew(job) {
      return changed(prep('UPDATE "orkalio:jobs" SET lease_until=? WHERE seq=? AND owner=?')
        .run(deadline(), job.seq, job.owner));
    },
    fail(job) {
      const row = prep(`UPDATE "orkalio:jobs" SET attempts=attempts+1,
        status=CASE WHEN attempts+1 >= max_attempts THEN 'dead' ELSE 'running' END,
        lease_until=? WHERE seq=? AND owner=? RETURNING status`).get(deadline(), job.seq, job.owner);
      if (!row) return "lost";
      return row.status === "dead" ? "dead" : "retry";
    },
    complete(job) {
      return db.transaction(() => {
        const removed = prep('DELETE FROM "orkalio:jobs" WHERE seq=? AND owner=?').run(job.seq, job.owner);
        if (!changed(removed)) return false;
        prep('UPDATE "orkalio:queue_totals" SET completed=completed+1 WHERE id=1').run();
        return true;
      });
    },
  };
}
