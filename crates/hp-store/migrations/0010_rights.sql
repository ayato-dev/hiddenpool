-- What an agent may do, one rule for each kind of things (06 §4), instead of one of three levels.
ALTER TABLE agent ADD COLUMN rights TEXT NOT NULL DEFAULT '{}';
UPDATE agent SET rights = CASE level
  WHEN 'look' THEN
    '{"see":"allow","open":"deny","edit":"deny","read_pages":"allow","use_pages":"deny","scripts":"deny","cookies":"deny","proxies":"deny","direct":"deny","programs":"deny","delete":"deny"}'
  WHEN 'all' THEN
    '{"see":"allow","open":"allow","edit":"allow","read_pages":"allow","use_pages":"allow","scripts":"allow","cookies":"ask","proxies":"allow","direct":"allow","programs":"allow","delete":"ask"}'
  ELSE
    '{"see":"allow","open":"allow","edit":"allow","read_pages":"allow","use_pages":"allow","scripts":"ask","cookies":"ask","proxies":"ask","direct":"ask","programs":"ask","delete":"ask"}'
END;
ALTER TABLE agent DROP COLUMN level;

-- Only opening past the proxy was asked about until now.
UPDATE agent_allowed SET command = command || '_direct'
  WHERE command IN ('profile_launch', 'profile_update');
