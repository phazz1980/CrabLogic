CREATE TABLE IF NOT EXISTS messages (
  chat_id INTEGER NOT NULL,
  message_id INTEGER NOT NULL,
  chat_title TEXT,
  user_id INTEGER,
  user_name TEXT,
  ts INTEGER NOT NULL,
  text TEXT NOT NULL,
  reply_to INTEGER,
  PRIMARY KEY (chat_id, message_id)
);
CREATE INDEX IF NOT EXISTS idx_chat_ts ON messages(chat_id, ts);

CREATE TABLE IF NOT EXISTS items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  author TEXT,
  chat_id INTEGER,
  src_message_id INTEGER,
  ts INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'open',
  note TEXT NOT NULL DEFAULT '',
  source TEXT NOT NULL DEFAULT 'user'
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_items_src ON items(kind, chat_id, src_message_id);

CREATE TABLE IF NOT EXISTS webhook_checks (
  checked_at INTEGER PRIMARY KEY,
  status TEXT NOT NULL,
  detail TEXT NOT NULL
);
