-- Subscriptions: addresses whose lists of proxies and VPN servers are read again and again. The
-- whole address is a secret, for it lets anybody in.
CREATE TABLE subscription (
  id            TEXT PRIMARY KEY CHECK (length(id) = 36),
  name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 400),
  host          TEXT NOT NULL,
  refresh_hours INTEGER NOT NULL CHECK (refresh_hours BETWEEN 1 AND 168),
  -- When it was read the last time, and why it could not be since.
  fetched_at    INTEGER,
  tried_at      INTEGER,
  problem       TEXT CHECK (problem IS NULL OR json_valid(problem)),
  usage         TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(usage)),
  created_at    INTEGER NOT NULL
) STRICT;
CREATE TRIGGER subscription_secret_cleanup AFTER DELETE ON subscription
BEGIN DELETE FROM secret WHERE owner_kind = 'subscription' AND owner_id = OLD.id; END;

ALTER TABLE route ADD COLUMN subscription_id TEXT REFERENCES subscription(id) ON DELETE SET NULL;
-- The subscription does not name it any more. Its profiles go on with it.
ALTER TABLE route ADD COLUMN is_gone INTEGER NOT NULL DEFAULT 0 CHECK (is_gone IN (0,1));
CREATE INDEX route_by_subscription ON route(subscription_id) WHERE subscription_id IS NOT NULL;
