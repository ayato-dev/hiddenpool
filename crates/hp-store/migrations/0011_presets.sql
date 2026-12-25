-- Devices the person has put aside for their profiles (04 §10.2). `parts` is JSON.
CREATE TABLE preset (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
  name_key   TEXT NOT NULL UNIQUE,
  engine     TEXT NOT NULL,
  parts      TEXT NOT NULL CHECK (json_valid(parts)),
  created_at INTEGER NOT NULL
) STRICT;
