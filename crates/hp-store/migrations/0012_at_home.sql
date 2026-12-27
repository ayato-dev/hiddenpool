-- For a profile with a password that has come in a file: how the things of the file are called here,
-- as JSON. What the profile names is seen only when somebody has given the password, and then this
-- is not needed any more.
ALTER TABLE profile_seal ADD COLUMN at_home TEXT CHECK (at_home IS NULL OR json_valid(at_home));
