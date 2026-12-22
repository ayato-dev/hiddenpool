-- What a page saw when the fingerprint checked itself, as JSON. A new fingerprint has none.
ALTER TABLE identity ADD COLUMN checked TEXT;
