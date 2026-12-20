CREATE TABLE IF NOT EXISTS webhook_checks (
  checked_at INTEGER PRIMARY KEY,
  status TEXT NOT NULL,
  detail TEXT NOT NULL
);
