-- Minimal sanitized SQLite seed mirroring ~/.local/share/opencode/opencode.db
-- (verified 2026-12-17: coexisting v1 and v2 tables).

CREATE TABLE session (
  id TEXT PRIMARY KEY,
  directory TEXT NOT NULL,
  title TEXT,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL
);

CREATE TABLE message (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL,
  data TEXT NOT NULL
);

CREATE TABLE part (
  id TEXT PRIMARY KEY,
  message_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL,
  data TEXT NOT NULL
);

CREATE TABLE session_v2 (
  id TEXT PRIMARY KEY,
  directory TEXT NOT NULL,
  title TEXT,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL
);

CREATE TABLE session_message (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  type TEXT NOT NULL,
  seq INTEGER NOT NULL,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL,
  data TEXT NOT NULL
);

CREATE TABLE session_part (
  message_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL,
  type TEXT NOT NULL,
  call_id TEXT,
  time_created INTEGER NOT NULL,
  time_updated INTEGER NOT NULL,
  data TEXT NOT NULL
);

INSERT INTO session (id, directory, title, time_created, time_updated)
VALUES ('ses_v1_0001', '/workspace/demo-repo', 'Legacy v1 session', 1797490000000, 1797490010000);

INSERT INTO message (id, session_id, time_created, time_updated, data)
VALUES ('msg_v1_0001', 'ses_v1_0001', 1797490001000, 1797490001000, '{"role":"user"}');

INSERT INTO part (id, message_id, session_id, time_created, time_updated, data)
VALUES ('prt_v1_0001', 'msg_v1_0001', 'ses_v1_0001', 1797490001000, 1797490001000, '{"type":"text","text":"Check FTS5 tokenizer config."}');

INSERT INTO session_v2 (id, directory, title, time_created, time_updated)
VALUES ('ses_v2_0001', '/workspace/demo-repo', 'Current v2 session', 1797498000000, 1797498020000);

INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data)
VALUES
  ('msg_v2_0001', 'ses_v2_0001', 'user', 1, 1797498001000, 1797498001000, '{"role":"user"}'),
  ('msg_v2_0002', 'ses_v2_0001', 'assistant', 2, 1797498005000, 1797498005000, '{"role":"assistant"}');

INSERT INTO session_part (message_id, session_id, ordinal, type, call_id, time_created, time_updated, data)
VALUES
  ('msg_v2_0001', 'ses_v2_0001', 0, 'text', NULL, 1797498001000, 1797498001000, '{"type":"text","text":"Verify porter unicode61 FTS5 ranking."}'),
  ('msg_v2_0002', 'ses_v2_0001', 0, 'text', NULL, 1797498005000, 1797498005000, '{"type":"text","text":"Verified: BM25 scores match expected fixture order."}');
