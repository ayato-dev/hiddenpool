-- A program that works with the profiles over MCP (06 §4). Of its key only the hash is kept.
CREATE TABLE agent (
  id           TEXT PRIMARY KEY CHECK (length(id) = 36),
  name         TEXT NOT NULL,
  name_key     TEXT NOT NULL UNIQUE,
  level        TEXT NOT NULL,
  key_hash     BLOB NOT NULL UNIQUE CHECK (length(key_hash) = 32),
  -- The last characters of the key, to tell one from another.
  hint         TEXT NOT NULL,
  created_at   INTEGER NOT NULL,
  last_used_at INTEGER
) STRICT;

-- The person has said yes for always. Without a profile: with every one.
CREATE TABLE agent_allowed (
  agent_id   TEXT NOT NULL REFERENCES agent(id) ON DELETE CASCADE,
  command    TEXT NOT NULL,
  profile_id TEXT REFERENCES profile(id) ON DELETE CASCADE
) STRICT;
CREATE UNIQUE INDEX agent_allowed_once
  ON agent_allowed(agent_id, command, COALESCE(profile_id, ''));

-- What agents have done (06 §6). The name stays when the agent is gone.
CREATE TABLE agent_journal (
  id       INTEGER PRIMARY KEY,
  at       INTEGER NOT NULL,
  agent_id TEXT REFERENCES agent(id) ON DELETE SET NULL,
  agent    TEXT NOT NULL,
  command  TEXT NOT NULL,
  profiles TEXT NOT NULL,
  site     TEXT,
  params   TEXT NOT NULL,
  consent  TEXT,
  error    TEXT,
  took_ms  INTEGER NOT NULL
) STRICT;
CREATE INDEX agent_journal_of ON agent_journal(agent_id, id);
