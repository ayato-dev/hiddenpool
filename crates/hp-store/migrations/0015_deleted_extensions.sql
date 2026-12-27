-- Extensions of Chromium that were deleted from the library: a profile loses what they have kept in
-- it when it opens the next time, however late that is.
CREATE TABLE deleted_extension (
  browser_id TEXT PRIMARY KEY CHECK (length(browser_id) = 32)
) STRICT, WITHOUT ROWID;
