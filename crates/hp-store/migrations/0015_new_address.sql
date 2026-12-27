-- Whoever does not want to hear that a proxy shows another address of the same country: for one
-- profile, whichever proxy it has, or for one proxy. The row of a profile with a password tells
-- nothing of it.
ALTER TABLE profile ADD COLUMN ignores_new_address INTEGER CHECK (ignores_new_address IN (0,1));
ALTER TABLE route ADD COLUMN ignores_new_address INTEGER NOT NULL DEFAULT 0
  CHECK (ignores_new_address IN (0,1));
