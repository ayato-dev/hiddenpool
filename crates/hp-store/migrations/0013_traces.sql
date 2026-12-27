-- Profiles that were deleted for good, until no older copy of the database knows of them either.
CREATE TABLE deleted_profile (
  id TEXT PRIMARY KEY CHECK (length(id) = 36)
) STRICT, WITHOUT ROWID;

-- A disposable profile leaves nothing behind: neither the devices it has passed for nor what
-- agents have done in it.
DELETE FROM identity_history WHERE profile_id IN (SELECT id FROM profile WHERE kind = 'disposable');
DELETE FROM agent_journal WHERE profiles <> '[]' AND NOT EXISTS (
  SELECT 1 FROM json_each(profiles)
  WHERE value NOT IN (SELECT id FROM profile WHERE kind = 'disposable'));
-- Of one with a password the journal tells no more than that something was done. Those that are
-- gone may have been of either kind.
UPDATE agent_journal SET site = NULL, params = '{}', profiles = (
  SELECT json_group_array(value) FROM json_each(profiles)
  WHERE value NOT IN (SELECT id FROM profile WHERE kind = 'disposable'))
WHERE EXISTS (
  SELECT 1 FROM json_each(profiles)
  WHERE value NOT IN (SELECT id FROM profile WHERE kind = 'persistent'));
