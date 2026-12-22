-- The library of extensions. `card` is JSON; the files of each version are in a folder of their
-- own, below the folder of the library.
CREATE TABLE extension (
  id             TEXT PRIMARY KEY CHECK (length(id) = 36),
  family         TEXT NOT NULL CHECK (family IN ('chromium', 'firefox')),
  browser_id     TEXT NOT NULL,
  folder         TEXT NOT NULL CHECK (length(folder) = 36),
  -- A newer version that wants more rights and waits for a word of the person, as JSON.
  waiting        TEXT CHECK (waiting IS NULL OR json_valid(waiting)),
  card           TEXT NOT NULL CHECK (json_valid(card)),
  created_at     INTEGER NOT NULL,
  UNIQUE (family, browser_id)
) STRICT;

CREATE TABLE extension_set (
  id         TEXT PRIMARY KEY CHECK (length(id) = 36),
  name       TEXT NOT NULL,
  name_key   TEXT NOT NULL UNIQUE,
  -- The identifiers of its extensions, as JSON.
  extensions TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(extensions)),
  created_at INTEGER NOT NULL
) STRICT;

-- What the profile has chosen: sets, and its own additions to them and exceptions from them.
ALTER TABLE profile ADD COLUMN extensions TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(extensions));
