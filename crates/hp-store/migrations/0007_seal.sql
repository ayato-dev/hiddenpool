-- A profile with a password (09 §5). In its row only the name, the group and the times are left;
-- everything else is in `hidden`, which opens with the key inside `envelope`.
CREATE TABLE profile_seal (
  profile_id    TEXT PRIMARY KEY REFERENCES profile(id) ON DELETE CASCADE,
  envelope      BLOB NOT NULL CHECK (length(envelope) = 112),
  nonce         BLOB NOT NULL CHECK (length(nonce) = 12),
  hidden        BLOB NOT NULL,
  -- The number of the archive with the data of the browser; 0 when there is none yet.
  generation    INTEGER NOT NULL CHECK (generation >= 0),
  archive_bytes INTEGER NOT NULL,
  open_bytes    INTEGER NOT NULL,
  sealed_at     INTEGER NOT NULL,
  -- The data lie unpacked in the folder of the profile, or are about to.
  is_open       INTEGER NOT NULL CHECK (is_open IN (0,1)),
  -- Only while they are open: the key under the key of the secrets, for the start after a crash.
  left_version  INTEGER,
  left_nonce    BLOB,
  left_key      BLOB
) STRICT;
