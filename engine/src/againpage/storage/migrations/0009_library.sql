-- 0.2.0 — Library + saved note summaries + configurable model timeout.

-- How long the engine waits for one model call (seconds). NULL = the
-- provider's built-in default (120 s OpenRouter, 300 s Ollama).
ALTER TABLE settings ADD COLUMN model_timeout_seconds INT;

-- On-demand long summaries ("the note, in full"), saved so reopening a note is
-- instant and free. Valid while the note's content, the model, the word count
-- and the voice prompt are unchanged; otherwise regenerated on next open.
CREATE TABLE note_expansions (
  note_id      UUID PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
  content_hash TEXT NOT NULL,
  model        TEXT NOT NULL,
  words        INT  NOT NULL,
  prompt_hash  TEXT NOT NULL,
  text         TEXT NOT NULL,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
