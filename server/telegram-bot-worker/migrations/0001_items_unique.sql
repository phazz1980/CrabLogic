-- Blocks concurrent duplicate /bug and /wish for the same source message.
-- NULL src_message_id (API-created items) stays unrestricted. Fails if duplicates already exist: remove them first.
CREATE UNIQUE INDEX IF NOT EXISTS idx_items_src ON items(kind, chat_id, src_message_id);
