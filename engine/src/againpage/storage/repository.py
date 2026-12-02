from __future__ import annotations
import json
import logging
from datetime import date, time
from uuid import UUID
from psycopg.rows import dict_row
from psycopg_pool import AsyncConnectionPool
from againpage.core.models import (SettingsRow, IssueRow, NewIssue,
    NewNote, NoteRow, LinkEdge, NoteNeighbor, ThemeRow, ClusterInput,
    SelectionContext, ThemeCtx, LinkCtx, IssueNote)

log = logging.getLogger(__name__)

THEME_FEEDBACK_WEIGHT = {"off": 0.3, "partly": 0.7, "spot_on": 1.15}

_SETTINGS_COLS = ("user_id","vault_paths","excluded_paths","profile_text","cadence_days",
    "delivery_time","reading_min","notes_per_issue","provider","ollama_endpoint",
    "embed_model","summary_model","writer_model","timezone",
    "writer_prompt","note_expand_prompt","note_expand_words","sync_interval_minutes",
    "openrouter_key","ollama_key","model_timeout_seconds")

# Advisory-lock key serialising the embedding-dimension DDL across processes.
_EMBED_DIM_LOCK = 0x41474E50  # "AGNP"

# pgvector HNSW dimension ceilings. A `vector` HNSW index is capped at 2000
# dims; the half-precision `halfvec` type lifts that to 4000. Beyond 4000 no
# HNSW index is possible (the `vector` column itself still stores up to 16000).
_HNSW_MAX_DIM = 2000
_HALFVEC_MAX_DIM = 4000


def _embedding_index_ddl(dim: int) -> str | None:
    """The ``CREATE INDEX`` for notes.embedding at ``dim`` dims, or None when no
    HNSW index can be built. At/below 2000 dims we index the ``vector`` column
    directly; above that we index its half-precision (``halfvec``) cast, which
    pgvector supports up to 4000 dims. Callers must skip index creation when this
    returns None. ``dim`` is an int interpolated into DDL (pgvector's type
    modifier cannot be a bind parameter)."""
    if dim <= _HNSW_MAX_DIM:
        return "CREATE INDEX idx_notes_embedding ON notes USING hnsw (embedding vector_cosine_ops)"
    if dim <= _HALFVEC_MAX_DIM:
        return (f"CREATE INDEX idx_notes_embedding ON notes "
                f"USING hnsw ((embedding::halfvec({dim})) halfvec_cosine_ops)")
    return None


async def _create_embedding_index(conn, dim: int) -> None:
    """Create the notes.embedding HNSW index appropriate for ``dim``, logging a
    clear message for the half-precision and no-index cases so an operator who
    picked a high-dimensional embedding model understands what happened."""
    ddl = _embedding_index_ddl(dim)
    if ddl is None:
        log.warning(
            "notes.embedding is %d-dim, above pgvector's %d-dim HNSW limit even "
            "for halfvec; skipping the ANN index. Nearest-note lookups will run "
            "a sequential scan — pick an embedding model of ≤4000 dims for "
            "an index.", dim, _HALFVEC_MAX_DIM)
        return
    await conn.execute(ddl)
    if dim > _HNSW_MAX_DIM:
        log.info(
            "notes.embedding is %d-dim, above pgvector's %d-dim `vector` HNSW "
            "limit; using a half-precision (halfvec) HNSW index instead.",
            dim, _HNSW_MAX_DIM)


def _embedding_distance_expr(dim: int) -> str:
    """The ``embedding <=> <param>`` cosine-distance SQL for a query of ``dim``
    dims, matching the index built by :func:`_embedding_index_ddl` so the planner
    can actually use it. Above 2000 dims the index is on the halfvec cast, so the
    query must cast both the column and the parameter to the same halfvec type
    (via ``::vector::halfvec`` so it works whether or not a pgvector adapter is
    registered on the connection)."""
    if _HNSW_MAX_DIM < dim <= _HALFVEC_MAX_DIM:
        return f"embedding::halfvec({dim}) <=> %s::vector::halfvec({dim})"
    return "embedding <=> %s::vector"

def _settings_row(d: dict) -> SettingsRow:
    return SettingsRow(**{k: d[k] for k in _SETTINGS_COLS})

def _issue_row(d: dict) -> IssueRow:
    return IssueRow(
        id=d["id"], user_id=d["user_id"], issue_no=d["issue_no"], issue_date=d["issue_date"],
        theme_id=d["theme_id"], theme_label=d["theme_label"], reading_min=d["reading_min"],
        word_target=d["word_target"], content=d["content"], payload=d["payload"],
        model=d["model"], status=d["status"], synced_at=d["synced_at"], created_at=d["created_at"],
        active=d["active"], favorite=d["favorite"])

def _parse_vector(value) -> list[float] | None:
    # pgvector's psycopg adapter decodes `vector` columns to list[float] once
    # register_vector_async() has run on the serving connection. If a pool
    # connection was configured before the `vector` extension existed (e.g. a
    # test drops+recreates the schema after the pool already opened its
    # min_size connections), the adapter registration is a no-op and psycopg
    # falls back to returning the column's raw text form, e.g. "[0.1,0.2]".
    # Parse defensively so callers always get list[float] regardless of when
    # the adapter was registered.
    if value is None:
        return None
    if isinstance(value, str):
        return [float(x) for x in value.strip("[]").split(",")] if value.strip("[]") else []
    return list(value)

def _note_row(d: dict) -> NoteRow:
    return NoteRow(id=d["id"], user_id=d["user_id"], vault_path=d["vault_path"], title=d["title"],
        content_hash=d["content_hash"], substantive=d["substantive"], summary=d["summary"],
        tags=list(d["tags"]), embedding=_parse_vector(d["embedding"]),
        active=d["active"], updated_at=d["updated_at"])

class Repository:
    def __init__(self, pool: AsyncConnectionPool):
        self.pool = pool

    async def ensure_local_user(self) -> UUID:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT id FROM users ORDER BY created_at LIMIT 1")
            row = await cur.fetchone()
            if row:
                uid = row["id"]
            else:
                cur = await conn.execute("INSERT INTO users DEFAULT VALUES RETURNING id")
                uid = (await cur.fetchone())["id"]
            await conn.execute(
                "INSERT INTO settings(user_id) VALUES (%s) ON CONFLICT DO NOTHING", (uid,))
            return uid

    async def get_settings(self, user_id: UUID) -> SettingsRow | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM settings WHERE user_id=%s", (user_id,))
            row = await cur.fetchone()
            return _settings_row(row) if row else None

    async def upsert_settings(self, user_id: UUID, patch: dict) -> SettingsRow:
        allowed = {k: v for k, v in patch.items() if k in _SETTINGS_COLS and k != "user_id"}
        if allowed:
            sets = ", ".join(f"{k}=%s" for k in allowed)
            async with self.pool.connection() as conn:
                await conn.execute(
                    f"UPDATE settings SET {sets} WHERE user_id=%s",
                    (*allowed.values(), user_id))
        return await self.get_settings(user_id)

    async def set_sync_state(self, user_id: UUID, *, scanned: int, synced: int, failed: int) -> None:
        async with self.pool.connection() as conn:
            await conn.execute(
                """INSERT INTO sync_state(user_id, scanned, synced, failed, last_synced_at)
                   VALUES (%s,%s,%s,%s, now())
                   ON CONFLICT (user_id) DO UPDATE SET
                     scanned=EXCLUDED.scanned, synced=EXCLUDED.synced,
                     failed=EXCLUDED.failed, last_synced_at=now()""",
                (user_id, scanned, synced, failed))

    async def get_sync_state(self, user_id: UUID) -> dict | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM sync_state WHERE user_id=%s", (user_id,))
            return await cur.fetchone()

    async def next_issue_no(self, user_id: UUID) -> int:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT COALESCE(MAX(issue_no),0)+1 as next_no FROM issues WHERE user_id=%s", (user_id,))
            row = await cur.fetchone()
            return row["next_no"]

    async def insert_issue(self, row: NewIssue) -> IssueRow:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """INSERT INTO issues(user_id,issue_no,issue_date,theme_id,theme_label,
                       reading_min,word_target,content,payload,model,status)
                   VALUES (%s,%s,%s,%s,%s,%s,%s,%s,%s,%s,%s) RETURNING *""",
                (row.user_id, row.issue_no, row.issue_date, row.theme_id, row.theme_label,
                 row.reading_min, row.word_target, json.dumps(row.content),
                 json.dumps(row.payload) if row.payload is not None else None,
                 row.model, row.status))
            return _issue_row(await cur.fetchone())

    async def latest_issue(self, user_id: UUID) -> IssueRow | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM issues WHERE user_id=%s ORDER BY issue_date DESC, created_at DESC LIMIT 1",
                (user_id,))
            row = await cur.fetchone()
            return _issue_row(row) if row else None

    async def get_issue(self, issue_id: UUID) -> IssueRow | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM issues WHERE id=%s", (issue_id,))
            row = await cur.fetchone()
            return _issue_row(row) if row else None

    async def set_issue_flags(self, issue_id: UUID, *, active: bool | None = None,
                              favorite: bool | None = None) -> IssueRow | None:
        sets: dict[str, bool] = {}
        if active is not None:
            sets["active"] = active
        if favorite is not None:
            sets["favorite"] = favorite
        if not sets:
            return await self.get_issue(issue_id)
        cols = ", ".join(f"{k}=%s" for k in sets)
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                f"UPDATE issues SET {cols} WHERE id=%s RETURNING *", (*sets.values(), issue_id))
            row = await cur.fetchone()
            return _issue_row(row) if row else None

    async def list_issues(self, user_id: UUID) -> list[IssueRow]:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM issues WHERE user_id=%s ORDER BY issue_date DESC, created_at DESC",
                (user_id,))
            return [_issue_row(r) for r in await cur.fetchall()]

    async def upsert_note(self, note: NewNote) -> NoteRow:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """INSERT INTO notes(user_id,vault_path,title,content_hash,substantive,
                        summary,tags,embedding,active,updated_at)
                   VALUES (%s,%s,%s,%s,%s,%s,%s,%s,TRUE,now())
                   ON CONFLICT (user_id,vault_path) DO UPDATE SET
                     title=EXCLUDED.title, content_hash=EXCLUDED.content_hash,
                     substantive=EXCLUDED.substantive, summary=EXCLUDED.summary,
                     tags=EXCLUDED.tags, embedding=EXCLUDED.embedding,
                     active=TRUE, updated_at=now()
                   RETURNING *""",
                (note.user_id, note.vault_path, note.title, note.content_hash, note.substantive,
                 note.summary, note.tags, note.embedding))
            return _note_row(await cur.fetchone())

    async def note_by_path(self, user_id, vault_path):
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM notes WHERE user_id=%s AND vault_path=%s", (user_id, vault_path))
            row = await cur.fetchone()
            return _note_row(row) if row else None

    async def note_by_title(self, user_id, title):
        """Most-recently-updated active note with this title — used to expand a
        note the reader clicked in an edition (editions reference notes by title).

        Tries an exact match first, then falls back to a format-insensitive one:
        an edition references a note by its markdown-cleaned title, which can
        differ from the stored title by emphasis markers, case, or surrounding
        whitespace (e.g. stored ``**The Engineers' Republic**`` vs referenced
        ``The Engineers' Republic``). Returns None if nothing matches at all."""
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM notes WHERE user_id=%s AND title=%s AND active "
                "ORDER BY updated_at DESC LIMIT 1", (user_id, title))
            row = await cur.fetchone()
            if row is None:
                cur = await conn.execute(
                    "SELECT * FROM notes WHERE user_id=%s AND active "
                    "AND lower(btrim(regexp_replace(title, '[*_`]', '', 'g'))) "
                    "  = lower(btrim(regexp_replace(%s, '[*_`]', '', 'g'))) "
                    "ORDER BY updated_at DESC LIMIT 1", (user_id, title))
                row = await cur.fetchone()
            return _note_row(row) if row else None

    async def note_by_id(self, user_id, note_id):
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM notes WHERE user_id=%s AND id=%s AND active", (user_id, note_id))
            row = await cur.fetchone()
            return _note_row(row) if row else None

    async def library(self, user_id) -> list[dict]:
        """Every active note in the vault (substantive or not) with what the
        Library shows: themes, link count, last edition it appeared in, and
        whether a long summary is saved. One query; ordered by title."""
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT n.id, n.title, n.vault_path, n.summary, n.tags, n.substantive, n.updated_at,
                          (SELECT count(*) FROM wikilinks w
                             WHERE w.src_note_id = n.id OR w.dst_note_id = n.id) AS link_count,
                          lf.issue_no AS featured_issue_no, lf.issue_date AS featured_date,
                          EXISTS (SELECT 1 FROM note_expansions e WHERE e.note_id = n.id) AS has_summary,
                          COALESCE(json_agg(json_build_object('id', t.id, 'label', t.label)
                                   ORDER BY nt.weight DESC) FILTER (WHERE t.id IS NOT NULL), '[]') AS themes
                   FROM notes n
                   LEFT JOIN note_themes nt ON nt.note_id = n.id
                   LEFT JOIN themes t ON t.id = nt.theme_id
                   LEFT JOIN LATERAL (
                     SELECT i.issue_no, i.issue_date FROM issue_notes ino
                     JOIN issues i ON i.id = ino.issue_id
                     WHERE ino.note_id = n.id ORDER BY i.issue_date DESC, i.issue_no DESC LIMIT 1
                   ) lf ON TRUE
                   WHERE n.user_id = %s AND n.active
                   GROUP BY n.id, lf.issue_no, lf.issue_date
                   ORDER BY lower(n.title)""", (user_id,))
            rows = await cur.fetchall()
            for r in rows:
                if isinstance(r["themes"], str):
                    r["themes"] = json.loads(r["themes"])
            return rows

    async def graph(self, user_id, *, neighbours: int = 4, keep: int = 2) -> dict:
        """Everything the Map draws, in a few set-based queries.

        - themes: id, label, note count
        - nodes: every active note with its primary (highest-weight) theme
        - links: wikilinks, undirected and deduplicated
        - similar: for each note its ``keep`` most similar notes it is NOT
          linked to (nearest ``neighbours`` via the HNSW index, one LATERAL
          query — scales with the vault instead of comparing every pair)."""
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT t.id, t.label, count(nt.note_id) FILTER (WHERE n.active) AS count
                   FROM themes t LEFT JOIN note_themes nt ON nt.theme_id = t.id
                   LEFT JOIN notes n ON n.id = nt.note_id
                   WHERE t.user_id = %s GROUP BY t.id ORDER BY t.label""", (user_id,))
            themes = await cur.fetchall()
            cur = await conn.execute(
                """SELECT n.id, n.title, n.substantive, n.updated_at, pt.theme_id,
                          (SELECT count(*) FROM wikilinks w
                             WHERE w.src_note_id = n.id OR w.dst_note_id = n.id) AS link_count
                   FROM notes n
                   LEFT JOIN LATERAL (SELECT nt.theme_id FROM note_themes nt WHERE nt.note_id = n.id
                                      ORDER BY nt.weight DESC LIMIT 1) pt ON TRUE
                   WHERE n.user_id = %s AND n.active ORDER BY n.title""", (user_id,))
            nodes = await cur.fetchall()
            cur = await conn.execute(
                """SELECT DISTINCT LEAST(w.src_note_id, w.dst_note_id) AS a,
                                   GREATEST(w.src_note_id, w.dst_note_id) AS b
                   FROM wikilinks w JOIN notes s ON s.id = w.src_note_id JOIN notes d ON d.id = w.dst_note_id
                   WHERE s.user_id = %s AND s.active AND d.active AND w.src_note_id <> w.dst_note_id""", (user_id,))
            links = await cur.fetchall()
        linked = {(r["a"], r["b"]) for r in links}

        dim = await self.embedding_dim()
        similar: list[dict] = []
        if dim:
            if _HNSW_MAX_DIM < dim <= _HALFVEC_MAX_DIM:
                dist = f"b.embedding::halfvec({dim}) <=> a.embedding::halfvec({dim})"
            else:
                dist = "b.embedding <=> a.embedding"
            async with self.pool.connection() as conn:
                conn.row_factory = dict_row
                cur = await conn.execute(
                    f"""SELECT a.id AS a, nb.id AS b, 1 - nb.d AS sim
                        FROM notes a
                        CROSS JOIN LATERAL (
                          SELECT b.id, ({dist}) AS d FROM notes b
                          WHERE b.user_id = a.user_id AND b.active AND b.substantive
                                AND b.embedding IS NOT NULL AND b.id <> a.id
                          ORDER BY {dist} LIMIT %s) nb
                        WHERE a.user_id = %s AND a.active AND a.substantive AND a.embedding IS NOT NULL""",
                    (neighbours, user_id))
                rows = await cur.fetchall()
            per_note: dict = {}
            for r in sorted(rows, key=lambda r: -float(r["sim"])):
                pair = (min(r["a"], r["b"]), max(r["a"], r["b"]))
                if pair in linked:
                    continue
                if len(per_note.setdefault(r["a"], [])) < keep:
                    per_note[r["a"]].append((pair, float(r["sim"])))
            best: dict = {}
            for lst in per_note.values():
                for pair, sim in lst:
                    best[pair] = max(sim, best.get(pair, -1.0))
            similar = [{"a": a, "b": b, "score": round(sim, 4)} for (a, b), sim in
                       sorted(best.items(), key=lambda kv: -kv[1])]
        return {"themes": themes, "nodes": nodes, "links": links, "similar": similar}

    async def note_links(self, note_id) -> list[dict]:
        """Notes this one links to or is linked from (deduplicated, active only)."""
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT DISTINCT n.id, n.title FROM wikilinks w
                   JOIN notes n ON n.id = CASE WHEN w.src_note_id = %s THEN w.dst_note_id
                                               ELSE w.src_note_id END
                   WHERE (w.src_note_id = %s OR w.dst_note_id = %s) AND n.active AND n.id <> %s
                   ORDER BY n.title""", (note_id, note_id, note_id, note_id))
            return await cur.fetchall()

    async def get_expansion(self, note_id) -> dict | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM note_expansions WHERE note_id=%s", (note_id,))
            return await cur.fetchone()

    async def save_expansion(self, note_id, *, content_hash: str, model: str, words: int,
                             prompt_hash: str, text: str) -> dict:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """INSERT INTO note_expansions(note_id, content_hash, model, words, prompt_hash, text)
                   VALUES (%s,%s,%s,%s,%s,%s)
                   ON CONFLICT (note_id) DO UPDATE SET content_hash=EXCLUDED.content_hash,
                     model=EXCLUDED.model, words=EXCLUDED.words, prompt_hash=EXCLUDED.prompt_hash,
                     text=EXCLUDED.text, created_at=now()
                   RETURNING *""", (note_id, content_hash, model, words, prompt_hash, text))
            return await cur.fetchone()

    async def active_notes(self, user_id):
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT * FROM notes WHERE user_id=%s AND active AND substantive", (user_id,))
            return [_note_row(r) for r in await cur.fetchall()]

    async def deactivate_missing(self, user_id, seen_paths: set[str]) -> int:
        async with self.pool.connection() as conn:
            cur = await conn.execute(
                "UPDATE notes SET active=FALSE WHERE user_id=%s AND active AND NOT (vault_path = ANY(%s))",
                (user_id, list(seen_paths)))
            return cur.rowcount

    async def replace_links(self, src_note_id, edges) -> None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            await conn.execute("DELETE FROM wikilinks WHERE src_note_id=%s", (src_note_id,))
            for e in edges:
                cur = await conn.execute(
                    "SELECT id FROM notes WHERE vault_path=%s LIMIT 1", (e.dst_vault_path,))
                dst = await cur.fetchone()
                if not dst:
                    continue
                await conn.execute(
                    """INSERT INTO wikilinks(src_note_id,dst_note_id,created_at,last_seen_at)
                       VALUES (%s,%s,now(),now()) ON CONFLICT DO NOTHING""",
                    (src_note_id, dst["id"]))

    async def nearest_notes(self, embedding, *, limit, exclude):
        # Distance expression must match the HNSW index built for this dimension
        # (halfvec cast above 2000 dims) or the planner falls back to a scan.
        dist = _embedding_distance_expr(len(embedding))
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                f"""SELECT id, vault_path, title, summary,
                          1 - ({dist}) AS similarity
                   FROM notes
                   WHERE active AND substantive AND embedding IS NOT NULL
                         AND NOT (id = ANY(%s))
                   ORDER BY {dist} LIMIT %s""",
                (embedding, list(exclude), embedding, limit))
            return [NoteNeighbor(note_id=r["id"], vault_path=r["vault_path"], title=r["title"],
                                 summary=r["summary"], similarity=float(r["similarity"]))
                    for r in await cur.fetchall()]

    async def replace_clustering(self, user_id, clusters: list[ClusterInput]) -> None:
        async with self.pool.connection() as conn:
            async with conn.transaction():
                # FK-safe: null issue references first (issues.theme_id has no
                # ON DELETE action, and issues keep a standalone theme_label
                # snapshot, so the displayed theme survives). Matches swap_reindex.
                await conn.execute(
                    "UPDATE issues SET theme_id=NULL WHERE user_id=%s AND theme_id IS NOT NULL", (user_id,))
                await conn.execute(
                    """DELETE FROM note_themes WHERE theme_id IN
                       (SELECT id FROM themes WHERE user_id=%s)""", (user_id,))
                await conn.execute("DELETE FROM themes WHERE user_id=%s", (user_id,))
                # A name the reader gave a theme in a review sticks while its notes are unchanged.
                conn.row_factory = dict_row
                cur = await conn.execute(
                    "SELECT membership_hash, label_override FROM theme_feedback "
                    "WHERE user_id=%s AND label_override IS NOT NULL", (user_id,))
                overrides = {r["membership_hash"]: r["label_override"] for r in await cur.fetchall()}
                for ci in clusters:
                    conn.row_factory = dict_row
                    cur = await conn.execute(
                        """INSERT INTO themes(user_id,label,centroid,membership_hash,last_visited_at)
                           VALUES (%s,%s,%s,%s,%s) RETURNING id""",
                        (user_id, overrides.get(ci.membership_hash, ci.label), ci.centroid,
                         ci.membership_hash, ci.last_visited_at))
                    theme_id = (await cur.fetchone())["id"]
                    for note_id in ci.member_ids:
                        await conn.execute(
                            """INSERT INTO note_themes(note_id,theme_id,weight)
                               VALUES (%s,%s,%s)""",
                            (note_id, theme_id, ci.weights.get(note_id, 1.0)))

    async def swap_reindex(self, user_id, *, dim: int, staged: list, labeled: list, seen_paths: set) -> None:
        """Apply a fully-computed re-index in ONE transaction: (re)set the
        embedding dimension, upsert every note's new summary/tags/embedding,
        deactivate notes no longer in the vault, and replace the themes. Nothing
        here does network I/O, so the transaction is short. Because it's atomic,
        a cancel/crash *before* this call leaves the old summaries, embeddings,
        and themes completely intact — readers on other connections see the old
        snapshot until this commits.

        ``staged``  : list[NewNote] (the freshly computed notes)
        ``labeled`` : list[(label:str, centroid:list[float], member_paths:list[str])]
        ``seen_paths``: every vault_path present this run (for deactivation)
        """
        from againpage.core.scoring import membership_hash
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            async with conn.transaction():
                await conn.execute("SELECT pg_advisory_xact_lock(%s)", (_EMBED_DIM_LOCK,))
                cur = await conn.execute(
                    "SELECT atttypmod FROM pg_attribute WHERE attrelid='notes'::regclass AND attname='embedding'")
                row = await cur.fetchone()
                current = row["atttypmod"] if row and row["atttypmod"] and row["atttypmod"] > 0 else None
                if current != dim:
                    await conn.execute("DROP INDEX IF EXISTS idx_notes_embedding")
                    await conn.execute(f"ALTER TABLE notes ALTER COLUMN embedding TYPE vector({dim}) USING NULL")
                    await conn.execute(f"ALTER TABLE themes ALTER COLUMN centroid TYPE vector({dim}) USING NULL")
                    await _create_embedding_index(conn, dim)
                path_to_id: dict[str, UUID] = {}
                for n in staged:
                    c = await conn.execute(
                        """INSERT INTO notes(user_id,vault_path,title,content_hash,substantive,
                                summary,tags,embedding,active,updated_at)
                           VALUES (%s,%s,%s,%s,%s,%s,%s,%s,TRUE,now())
                           ON CONFLICT (user_id,vault_path) DO UPDATE SET
                             title=EXCLUDED.title, content_hash=EXCLUDED.content_hash,
                             substantive=EXCLUDED.substantive, summary=EXCLUDED.summary,
                             tags=EXCLUDED.tags, embedding=EXCLUDED.embedding, active=TRUE, updated_at=now()
                           RETURNING id, vault_path""",
                        (n.user_id, n.vault_path, n.title, n.content_hash, n.substantive,
                         n.summary, n.tags, n.embedding))
                    r = await c.fetchone()
                    path_to_id[r["vault_path"]] = r["id"]
                await conn.execute(
                    "UPDATE notes SET active=FALSE WHERE user_id=%s AND active AND NOT (vault_path = ANY(%s))",
                    (user_id, list(seen_paths)))
                # Replace themes (FK-safe: null issue references first).
                await conn.execute("UPDATE issues SET theme_id=NULL WHERE user_id=%s AND theme_id IS NOT NULL", (user_id,))
                await conn.execute(
                    "DELETE FROM note_themes WHERE theme_id IN (SELECT id FROM themes WHERE user_id=%s)", (user_id,))
                await conn.execute("DELETE FROM themes WHERE user_id=%s", (user_id,))
                for label, centroid, member_paths in labeled:
                    member_ids = [path_to_id[p] for p in member_paths if p in path_to_id]
                    if not member_ids:
                        continue
                    cur2 = await conn.execute(
                        """INSERT INTO themes(user_id,label,centroid,membership_hash,last_visited_at)
                           VALUES (%s,%s,%s,%s,NULL) RETURNING id""",
                        (user_id, label, centroid, membership_hash(member_ids)))
                    theme_id = (await cur2.fetchone())["id"]
                    for note_id in member_ids:
                        await conn.execute(
                            "INSERT INTO note_themes(note_id,theme_id,weight) VALUES (%s,%s,1.0)",
                            (note_id, theme_id))

    async def embedding_dim(self) -> int | None:
        """Declared dimension of notes.embedding (pgvector stores it in
        atttypmod), or None if the column is a dimensionless vector."""
        async with self.pool.connection() as conn:
            cur = await conn.execute(
                "SELECT atttypmod FROM pg_attribute "
                "WHERE attrelid='notes'::regclass AND attname='embedding'")
            row = await cur.fetchone()
        mod = row[0] if row else None
        return mod if mod and mod > 0 else None

    async def ensure_embedding_dim(self, dim: int) -> bool:
        """Make notes.embedding / themes.centroid VECTOR(``dim``). If the
        dimension already matches, do nothing. Otherwise recreate the columns
        and the HNSW index at ``dim`` and invalidate derived data (all
        embeddings, themes, and issue theme links) so the next re-index
        rebuilds them — vectors of different dimensions are not comparable, so
        the whole library must be re-embedded with one model at a time.

        Returns True if the dimension was changed. Serialised with a
        transaction-scoped advisory lock so concurrent API/worker starts don't
        race on the DDL. ``dim`` is coerced to int and interpolated into the
        DDL (pgvector's type modifier cannot be a bind parameter)."""
        dim = int(dim)
        if dim <= 0:
            return False
        async with self.pool.connection() as conn:
            async with conn.transaction():
                await conn.execute("SELECT pg_advisory_xact_lock(%s)", (_EMBED_DIM_LOCK,))
                cur = await conn.execute(
                    "SELECT atttypmod FROM pg_attribute "
                    "WHERE attrelid='notes'::regclass AND attname='embedding'")
                row = await cur.fetchone()
                current = row[0] if row and row[0] and row[0] > 0 else None
                if current == dim:
                    return False
                await conn.execute("DROP INDEX IF EXISTS idx_notes_embedding")
                await conn.execute(f"ALTER TABLE notes ALTER COLUMN embedding TYPE vector({dim}) USING NULL")
                # Derived data is now the wrong dimension — clear it. Null the
                # issue->theme links first (that FK has no ON DELETE action).
                await conn.execute("UPDATE issues SET theme_id = NULL WHERE theme_id IS NOT NULL")
                await conn.execute("DELETE FROM note_themes")
                await conn.execute("DELETE FROM themes")
                await conn.execute(f"ALTER TABLE themes ALTER COLUMN centroid TYPE vector({dim}) USING NULL")
                await _create_embedding_index(conn, dim)
                # Force every note to re-embed on the next ingest (the content
                # hash gate would otherwise skip unchanged files).
                await conn.execute("UPDATE notes SET content_hash = ''")
                return True

    async def themes(self, user_id) -> list[ThemeRow]:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM themes WHERE user_id=%s", (user_id,))
            return [ThemeRow(id=r["id"], user_id=r["user_id"], label=r["label"],
                centroid=_parse_vector(r["centroid"]),
                membership_hash=r["membership_hash"], last_visited_at=r["last_visited_at"],
                created_at=r["created_at"]) for r in await cur.fetchall()]

    async def theme_members(self, theme_id) -> list[NoteRow]:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT n.* FROM notes n JOIN note_themes nt ON nt.note_id=n.id
                   WHERE nt.theme_id=%s AND n.active""", (theme_id,))
            return [_note_row(r) for r in await cur.fetchall()]

    async def last_surfaced(self, user_id):
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT ino.note_id, MAX(i.issue_date) AS d
                   FROM issue_notes ino JOIN issues i ON i.id = ino.issue_id
                   WHERE i.user_id=%s GROUP BY ino.note_id""", (user_id,))
            return {r["note_id"]: r["d"] for r in await cur.fetchall()}

    async def record_issue_notes(self, issue_id, rows) -> None:
        async with self.pool.connection() as conn:
            for r in rows:
                await conn.execute(
                    """INSERT INTO issue_notes(issue_id,note_id,role,theme_angle)
                       VALUES (%s,%s,%s,%s) ON CONFLICT DO NOTHING""",
                    (issue_id, r.note_id, r.role, r.theme_angle))

    async def touch_theme_visited(self, theme_id, when) -> None:
        async with self.pool.connection() as conn:
            await conn.execute("UPDATE themes SET last_visited_at=%s WHERE id=%s", (when, theme_id))

    async def touch_link_seen(self, src, dst, when) -> None:
        async with self.pool.connection() as conn:
            await conn.execute(
                """UPDATE wikilinks SET last_seen_at=%s
                   WHERE (src_note_id=%s AND dst_note_id=%s) OR (src_note_id=%s AND dst_note_id=%s)""",
                (when, src, dst, dst, src))

    async def build_selection_context(self, user_id):
        notes = {n.id: n for n in await self.active_notes(user_id)}
        theme_rows = await self.themes(user_id)
        themes = []
        for t in theme_rows:
            members = await self.theme_members(t.id)
            themes.append(ThemeCtx(theme_id=t.id, label=t.label, centroid=t.centroid or [0.0]*768,
                last_visited_at=t.last_visited_at, member_ids=[m.id for m in members]))
        surfaced = await self.last_surfaced(user_id)
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT src_note_id, dst_note_id, created_at, last_seen_at FROM wikilinks
                   WHERE src_note_id IN (SELECT id FROM notes WHERE user_id=%s)""", (user_id,))
            links = [LinkCtx(src=r["src_note_id"], dst=r["dst_note_id"],
                created_at=r["created_at"], last_seen_at=r["last_seen_at"]) for r in await cur.fetchall()]
            cur = await conn.execute(
                "SELECT membership_hash, verdict FROM theme_feedback WHERE user_id=%s AND verdict IS NOT NULL",
                (user_id,))
            verdicts = {r["membership_hash"]: r["verdict"] for r in await cur.fetchall()}
            cur = await conn.execute(
                "SELECT note_a, note_b FROM pair_feedback WHERE user_id=%s AND verdict IN ('not_really','knew_it')",
                (user_id,))
            blocked = {frozenset((r["note_a"], r["note_b"])) for r in await cur.fetchall()}
        hashes = {t.id: t.membership_hash for t in theme_rows}
        for t in themes:
            t.feedback_weight = THEME_FEEDBACK_WEIGHT.get(verdicts.get(hashes.get(t.theme_id)), 1.0)
        settings = await self.get_settings(user_id)
        return SelectionContext(themes=themes, notes_by_id=notes, surfaced=surfaced,
            links=links, notes_per_issue=settings.notes_per_issue if settings else 3,
            blocked_pairs=blocked)

    # ---- Edition reviews ------------------------------------------------------------

    async def get_review(self, issue_id) -> dict | None:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute("SELECT * FROM issue_reviews WHERE issue_id=%s", (issue_id,))
            return await cur.fetchone()

    async def save_review(self, user_id, issue, review: dict) -> dict:
        """Save the review and the feedback it leaves behind: pair verdicts (by
        note id), and the theme verdict/rename (by the theme's membership)."""
        from psycopg.types.json import Jsonb
        pairs: list[tuple] = []                       # resolve titles BEFORE taking a connection
        for c in review.get("connections") or []:
            if not c.get("verdict"):
                continue
            ids = []
            for title in (c.get("a"), c.get("b")):
                n = await self.note_by_title(user_id, title or "")
                if n:
                    ids.append(n.id)
            if len(ids) == 2 and ids[0] != ids[1]:
                a, b = sorted(ids)
                pairs.append((a, b, c["verdict"]))
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            async with conn.transaction():
                cur = await conn.execute(
                    """INSERT INTO issue_reviews(issue_id, user_id, rating, theme_verdict, theme_rename,
                                                 sections, connections, note, updated_at)
                       VALUES (%s,%s,%s,%s,%s,%s,%s,%s, now())
                       ON CONFLICT (issue_id) DO UPDATE SET rating=EXCLUDED.rating,
                         theme_verdict=EXCLUDED.theme_verdict, theme_rename=EXCLUDED.theme_rename,
                         sections=EXCLUDED.sections, connections=EXCLUDED.connections,
                         note=EXCLUDED.note, updated_at=now()
                       RETURNING *""",
                    (issue.id, user_id, review.get("rating"), review.get("theme_verdict"),
                     review.get("theme_rename"), Jsonb(review.get("sections") or {}),
                     Jsonb(review.get("connections") or []), review.get("note")))
                saved = await cur.fetchone()
                for a, b, verdict in pairs:
                    await conn.execute(
                        """INSERT INTO pair_feedback(user_id, note_a, note_b, verdict, updated_at)
                           VALUES (%s,%s,%s,%s, now())
                           ON CONFLICT (user_id, note_a, note_b) DO UPDATE SET verdict=EXCLUDED.verdict,
                             updated_at=now()""", (user_id, a, b, verdict))
                if issue.theme_id and (review.get("theme_verdict") or review.get("theme_rename")):
                    cur = await conn.execute("SELECT membership_hash FROM themes WHERE id=%s", (issue.theme_id,))
                    row = await cur.fetchone()
                    if row and row["membership_hash"]:
                        rename = (review.get("theme_rename") or "").strip() or None
                        await conn.execute(
                            """INSERT INTO theme_feedback(user_id, membership_hash, verdict, label_override, updated_at)
                               VALUES (%s,%s,%s,%s, now())
                               ON CONFLICT (user_id, membership_hash) DO UPDATE SET verdict=EXCLUDED.verdict,
                                 label_override=COALESCE(EXCLUDED.label_override, theme_feedback.label_override),
                                 updated_at=now()""",
                            (user_id, row["membership_hash"], review.get("theme_verdict"), rename))
                        if rename:
                            await conn.execute("UPDATE themes SET label=%s WHERE id=%s", (rename, issue.theme_id))
            return saved

    async def review_ratings(self, user_id) -> dict:
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                "SELECT issue_id, rating FROM issue_reviews WHERE user_id=%s", (user_id,))
            return {r["issue_id"]: r["rating"] for r in await cur.fetchall()}

    async def reader_feedback(self, user_id, *, last: int = 10) -> dict | None:
        """What the writer is told: sections the reader wants more/less of (net
        thumbs over the last ``last`` reviews), their recent notes to the editor,
        and the average rating. None until there is at least one review."""
        async with self.pool.connection() as conn:
            conn.row_factory = dict_row
            cur = await conn.execute(
                """SELECT rating, sections, note FROM issue_reviews WHERE user_id=%s
                   ORDER BY updated_at DESC LIMIT %s""", (user_id, last))
            rows = await cur.fetchall()
        if not rows:
            return None
        net: dict[str, int] = {}
        for r in rows:
            for k, v in (r["sections"] or {}).items():
                net[k] = net.get(k, 0) + (1 if v > 0 else -1 if v < 0 else 0)
        ratings = [r["rating"] for r in rows if r["rating"]]
        notes = [r["note"].strip()[:300] for r in rows if (r["note"] or "").strip()][:3]
        fb = {"more_of": sorted(k for k, v in net.items() if v > 0),
              "less_of": sorted(k for k, v in net.items() if v < 0),
              "editor_notes": notes}
        if ratings:
            fb["avg_rating"] = round(sum(ratings) / len(ratings), 1)
        return fb if (fb["more_of"] or fb["less_of"] or fb["editor_notes"] or ratings) else None
