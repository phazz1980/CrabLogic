CREATE TABLE IF NOT EXISTS installs (
  install_id TEXT PRIMARY KEY,
  first_seen INTEGER NOT NULL,
  last_seen  INTEGER NOT NULL,
  version    TEXT,
  os         TEXT,
  os_version TEXT,
  arch       TEXT,
  lang       TEXT,
  country    TEXT
);
CREATE TABLE IF NOT EXISTS events (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  install_id TEXT NOT NULL,
  ts         INTEGER NOT NULL,
  type       TEXT NOT NULL,
  data       TEXT NOT NULL,
  country    TEXT
);
CREATE INDEX IF NOT EXISTS events_install_ts ON events(install_id, ts);
CREATE INDEX IF NOT EXISTS events_type ON events(type);
CREATE INDEX IF NOT EXISTS installs_last_seen ON installs(last_seen);
