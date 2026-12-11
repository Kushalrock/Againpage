-- Export the Python engine's Postgres data as one JSON document for
-- `againpage-server import`. Run on the old server:
--   docker compose exec -T db psql -U postgres -d againpage -Atf - < export-postgres.sql > export.json
SELECT json_build_object(
  'settings',        (SELECT coalesce(json_agg(row_to_json(s)), '[]') FROM settings s),
  'notes',           (SELECT coalesce(json_agg(json_build_object(
                         'id', n.id, 'vault_path', n.vault_path, 'title', n.title, 'content_hash', n.content_hash,
                         'substantive', n.substantive, 'summary', n.summary, 'tags', n.tags,
                         'embedding', n.embedding::text, 'active', n.active,
                         'created_at', n.created_at, 'updated_at', n.updated_at)), '[]') FROM notes n),
  'wikilinks',       (SELECT coalesce(json_agg(row_to_json(w)), '[]') FROM wikilinks w),
  'issues',          (SELECT coalesce(json_agg(row_to_json(i)), '[]') FROM issues i),
  'issue_notes',     (SELECT coalesce(json_agg(row_to_json(x)), '[]') FROM issue_notes x),
  'note_expansions', (SELECT coalesce(json_agg(row_to_json(e)), '[]') FROM note_expansions e),
  'issue_reviews',   (SELECT coalesce(json_agg(row_to_json(r)), '[]') FROM issue_reviews r),
  'pair_feedback',   (SELECT coalesce(json_agg(row_to_json(p)), '[]') FROM pair_feedback p),
  'theme_feedback',  (SELECT coalesce(json_agg(row_to_json(t)), '[]') FROM theme_feedback t),
  'sync_state',      (SELECT coalesce(json_agg(row_to_json(y)), '[]') FROM sync_state y)
);
