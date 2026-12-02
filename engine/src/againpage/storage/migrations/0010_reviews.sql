-- 0.2.2 — Edition reviews, and the feedback they leave behind to steer future editions.

-- One review per edition (editable). Sections: {"lead": 1, "questions": -1, ...}.
-- Connections as shown in the edition: [{"a": "...", "b": "...", "verdict": "good"}].
CREATE TABLE issue_reviews (
  issue_id      UUID PRIMARY KEY REFERENCES issues(id) ON DELETE CASCADE,
  user_id       UUID NOT NULL REFERENCES users(id),
  rating        INT CHECK (rating BETWEEN 1 AND 5),
  theme_verdict TEXT CHECK (theme_verdict IN ('spot_on', 'partly', 'off')),
  theme_rename  TEXT,
  sections      JSONB NOT NULL DEFAULT '{}',
  connections   JSONB NOT NULL DEFAULT '[]',
  note          TEXT,
  updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Latest verdict on a pair of notes the editor connected (note_a < note_b).
-- 'not_really' / 'knew_it' pairs are never suggested as connections again.
CREATE TABLE pair_feedback (
  user_id    UUID NOT NULL REFERENCES users(id),
  note_a     UUID NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  note_b     UUID NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  verdict    TEXT NOT NULL CHECK (verdict IN ('good', 'not_really', 'knew_it')),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, note_a, note_b)
);

-- Feedback on a theme, keyed by its membership so it survives re-clustering
-- while the theme keeps the same notes (and lapses when the theme changes).
CREATE TABLE theme_feedback (
  user_id         UUID NOT NULL REFERENCES users(id),
  membership_hash TEXT NOT NULL,
  verdict         TEXT CHECK (verdict IN ('spot_on', 'partly', 'off')),
  label_override  TEXT,
  updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, membership_hash)
);
