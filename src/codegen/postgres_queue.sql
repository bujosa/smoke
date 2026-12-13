
CREATE TABLE IF NOT EXISTS "orkalio:jobs" (
  seq BIGSERIAL PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  topic TEXT NOT NULL,
  payload TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','running','dead')),
  attempts INTEGER NOT NULL DEFAULT 0,
  max_attempts INTEGER NOT NULL,
  owner TEXT,
  lease_until TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS "orkalio:runnable" ON "orkalio:jobs"(seq) WHERE status != 'dead';
CREATE TABLE IF NOT EXISTS "orkalio:queue_totals" (
  id INTEGER PRIMARY KEY, completed BIGINT NOT NULL DEFAULT 0
);
INSERT INTO "orkalio:queue_totals"(id) VALUES(1) ON CONFLICT DO NOTHING;
