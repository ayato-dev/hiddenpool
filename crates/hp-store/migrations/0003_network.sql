-- Proxies. A proxy is one row; its password lives apart, encrypted.
ALTER TABLE route ADD COLUMN name_key TEXT NOT NULL DEFAULT '';
-- What a proxy or a chain consists of, without secrets.
ALTER TABLE route ADD COLUMN params TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(params));
-- Stays 1 when the password is lost, so that the person is asked for it again.
ALTER TABLE route ADD COLUMN has_password INTEGER NOT NULL DEFAULT 0 CHECK (has_password IN (0,1));
-- The same for the same proxy with the same login and password; finds what is there already.
ALTER TABLE route ADD COLUMN mark TEXT;
-- The direct way keeps an empty key: a person may call a proxy "Direct".
CREATE UNIQUE INDEX route_by_name ON route(name_key);
CREATE INDEX route_by_mark ON route(mark) WHERE mark IS NOT NULL;

CREATE TABLE route_hop (
  chain_id TEXT NOT NULL REFERENCES route(id) ON DELETE CASCADE,
  position INTEGER NOT NULL CHECK (position >= 0),
  hop_id   TEXT NOT NULL REFERENCES route(id) ON DELETE RESTRICT,
  PRIMARY KEY (chain_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX route_hop_by_hop ON route_hop(hop_id);

-- The latest checks of each route, for its page and for the starts that follow soon.
CREATE TABLE route_check (
  id         INTEGER PRIMARY KEY,
  route_id   TEXT NOT NULL REFERENCES route(id) ON DELETE CASCADE,
  checked_at INTEGER NOT NULL,
  report     TEXT NOT NULL CHECK (json_valid(report))
) STRICT;
CREATE INDEX route_check_by_route ON route_check(route_id, checked_at DESC);

-- "Open as it is": the place a profile may go online from although its fingerprint tells of
-- another one.
ALTER TABLE profile ADD COLUMN accepted_place TEXT
  CHECK (accepted_place IS NULL OR json_valid(accepted_place));

CREATE TABLE secret (
  owner_kind  TEXT NOT NULL CHECK (owner_kind IN ('route','subscription','app')),
  owner_id    TEXT NOT NULL,
  field       TEXT NOT NULL,
  key_version INTEGER NOT NULL,
  nonce       BLOB NOT NULL CHECK (length(nonce) = 12),
  ciphertext  BLOB NOT NULL CHECK (length(ciphertext) BETWEEN 16 AND 65552),
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (owner_kind, owner_id, field)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER route_secret_cleanup AFTER DELETE ON route
BEGIN DELETE FROM secret WHERE owner_kind = 'route' AND owner_id = OLD.id; END;

-- The key itself is in the Credential Manager. The value here opens only with it.
CREATE TABLE vault_meta (
  id               INTEGER PRIMARY KEY CHECK (id = 1),
  mode             TEXT NOT NULL CHECK (mode IN ('os_keychain')),
  key_version      INTEGER NOT NULL CHECK (key_version >= 1),
  check_nonce      BLOB NOT NULL CHECK (length(check_nonce) = 12),
  check_ciphertext BLOB NOT NULL,
  created_at       INTEGER NOT NULL
) STRICT;
