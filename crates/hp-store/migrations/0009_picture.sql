-- The picture a person has chosen for the profile, as JSON. Without one the program draws a
-- beast from the id.
ALTER TABLE profile ADD COLUMN picture TEXT;
