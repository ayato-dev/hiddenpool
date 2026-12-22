CREATE TABLE profile_group (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
  name_key   TEXT NOT NULL UNIQUE,
  color      TEXT NOT NULL,
  position   INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE profile_stage (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
  name_key   TEXT NOT NULL UNIQUE,
  color      TEXT NOT NULL,
  position   INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

-- The network stage adds what a proxy needs; until then there is only the direct route.
CREATE TABLE route (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
  kind       TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO route VALUES ('00000000-0000-0000-0000-000000000001', 'Direct', 'direct', 0, 0);

-- A sealed profile keeps in the open only its name, group and folder (09 §5.1); its other
-- columns are NULL. Every other profile has all of them.
CREATE TABLE profile (
  id             TEXT PRIMARY KEY CHECK (length(id) = 36),
  name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
  name_key       TEXT NOT NULL,
  group_id       TEXT REFERENCES profile_group(id) ON DELETE SET NULL,
  stage_id       TEXT REFERENCES profile_stage(id) ON DELETE SET NULL,
  pinned         INTEGER CHECK (pinned IN (0,1)),
  sealed         INTEGER NOT NULL DEFAULT 0 CHECK (sealed IN (0,1)),
  note           TEXT DEFAULT '' CHECK (length(note) <= 20000),
  engine         TEXT,
  engine_version TEXT,
  route_id       TEXT REFERENCES route(id) ON DELETE RESTRICT,
  kind           TEXT CHECK (kind IN ('persistent','disposable')),
  launch_mode    TEXT CHECK (launch_mode IN ('normal','managed')),
  skip_direct_prompt INTEGER CHECK (skip_direct_prompt IN (0,1)),
  launch         TEXT CHECK (json_valid(launch)),
  launch_schema  INTEGER,
  dir_name       TEXT NOT NULL UNIQUE,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  last_launch_at INTEGER,
  last_stop_at   INTEGER,
  last_exit      TEXT CHECK (last_exit IS NULL OR json_valid(last_exit)),
  deleted_at     INTEGER,
  CHECK (sealed = 1 OR (engine IS NOT NULL AND engine_version IS NOT NULL AND route_id IS NOT NULL
                        AND pinned IS NOT NULL AND kind IS NOT NULL AND launch_mode IS NOT NULL
                        AND skip_direct_prompt IS NOT NULL AND launch IS NOT NULL
                        AND launch_schema IS NOT NULL AND note IS NOT NULL))
) STRICT;
CREATE INDEX profile_by_group  ON profile(group_id) WHERE deleted_at IS NULL;
CREATE INDEX profile_by_stage  ON profile(stage_id) WHERE deleted_at IS NULL;
CREATE INDEX profile_by_route  ON profile(route_id);
CREATE INDEX profile_by_engine ON profile(engine, engine_version);
CREATE INDEX profile_by_name   ON profile(name_key);
CREATE INDEX profile_in_trash  ON profile(deleted_at) WHERE deleted_at IS NOT NULL;

CREATE TABLE tag (
  id       INTEGER PRIMARY KEY,
  name     TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
  name_key TEXT NOT NULL UNIQUE
) STRICT;

CREATE TABLE profile_tag (
  profile_id TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  tag_id     INTEGER NOT NULL REFERENCES tag(id) ON DELETE CASCADE,
  PRIMARY KEY (profile_id, tag_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX profile_tag_by_tag ON profile_tag(tag_id);

-- What sites see of the computer behind a profile (04 §3.5). Written together with the profile.
CREATE TABLE identity (
  profile_id   TEXT PRIMARY KEY REFERENCES profile(id) ON DELETE CASCADE,
  seed         TEXT NOT NULL,
  data_version TEXT NOT NULL,
  schema       INTEGER NOT NULL,
  payload      TEXT NOT NULL CHECK (json_valid(payload)),
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX identity_by_seed ON identity(seed);

-- The latest replaced identities of each profile.
CREATE TABLE identity_history (
  id          TEXT PRIMARY KEY CHECK (length(id) = 36),
  profile_id  TEXT NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
  schema      INTEGER NOT NULL,
  payload     TEXT NOT NULL CHECK (json_valid(payload)),
  reason      TEXT NOT NULL,
  replaced_at INTEGER NOT NULL
) STRICT;
CREATE INDEX identity_history_by_profile ON identity_history(profile_id, replaced_at DESC);
