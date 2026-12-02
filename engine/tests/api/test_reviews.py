import os
from datetime import date
from anyio.from_thread import start_blocking_portal
from fastapi.testclient import TestClient
from againpage.storage import db, migrate
from againpage.storage.repository import Repository
from againpage.core.models import NewIssue, NewNote, ClusterInput
from againpage.api.app import create_app
from againpage.generation.payload import build_payload, manual_payload


async def _prep():
    pool = db.make_pool(os.environ.get("DATABASE_URL", db.DEFAULT_DSN))
    async with pool.connection() as conn:
        await conn.execute("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
    await migrate.apply(pool)
    repo = Repository(pool)
    uid = await repo.ensure_local_user()
    a = await repo.upsert_note(NewNote(user_id=uid, vault_path="/nope/a.md", title="Amor Fati",
        content_hash="ha", substantive=True, summary="s", tags=[], embedding=[0.1] * 768))
    b = await repo.upsert_note(NewNote(user_id=uid, vault_path="/nope/b.md", title="Dichotomy of Control",
        content_hash="hb", substantive=True, summary="s", tags=[], embedding=[0.2] * 768))
    await repo.replace_clustering(uid, [ClusterInput(label="Stoicism", centroid=[0.1] * 768,
        membership_hash="mh-stoic", member_ids=[a.id, b.id])])
    theme = (await repo.themes(uid))[0]
    issue = await repo.insert_issue(NewIssue(user_id=uid, issue_no=1, issue_date=date(2026, 12, 1),
        theme_id=theme.id, theme_label="Stoicism", reading_min=5, word_target=800,
        content={"title": "T", "dek": "d", "standfirst": "s", "sources": [], "lead": "l",
                 "connections": [{"flavor": "discovery", "a": "Amor Fati", "b": "Dichotomy of Control",
                                  "overlap": "o", "text": "t"}]}))
    return repo, uid, issue, (a, b)


def _client(portal, repo):
    c = TestClient(create_app(repo)); c.portal = portal
    return c


REVIEW = {"rating": 4, "theme_verdict": "off", "theme_rename": "Choosing what happens",
          "sections": {"lead": 1, "questions": -1},
          "connections": [{"a": "Amor Fati", "b": "Dichotomy of Control", "verdict": "not_really"}],
          "note": "Shorter questions please."}


def test_review_round_trip_and_archive_rating():
    with start_blocking_portal() as portal:
        repo, _, issue, _ = portal.call(_prep)
        client = _client(portal, repo)
        empty = client.get(f"/issues/{issue.id}/review").json()
        assert empty["reviewed"] is False and empty["theme_label"] == "Stoicism"
        saved = client.put(f"/issues/{issue.id}/review", json=REVIEW).json()
        assert saved["reviewed"] is True and saved["rating"] == 4 and saved["sections"] == {"lead": 1, "questions": -1}
        again = client.get(f"/issues/{issue.id}/review").json()
        assert again["connections"][0]["verdict"] == "not_really" and again["note"] == "Shorter questions please."
        items = client.get("/issues").json()["groups"][0]["items"]
        assert items[0]["rating"] == 4
        # editing replaces the review
        assert client.put(f"/issues/{issue.id}/review", json={**REVIEW, "rating": 5}).json()["rating"] == 5


def test_review_validation():
    with start_blocking_portal() as portal:
        repo, _, issue, _ = portal.call(_prep)
        client = _client(portal, repo)
        assert client.put(f"/issues/{issue.id}/review", json={"rating": 7}).status_code == 422
        assert client.put(f"/issues/{issue.id}/review", json={"sections": {"nope": 1}}).status_code == 422
        assert client.put(f"/issues/{issue.id}/review", json={"theme_verdict": "meh"}).status_code == 422
        assert client.put("/issues/00000000-0000-0000-0000-000000000000/review", json={}).status_code == 404


def test_review_steers_selection_theme_name_and_writer():
    with start_blocking_portal() as portal:
        repo, uid, issue, (a, b) = portal.call(_prep)
        client = _client(portal, repo)
        assert portal.call(repo.reader_feedback, uid) is None
        client.put(f"/issues/{issue.id}/review", json=REVIEW)

        ctx = portal.call(repo.build_selection_context, uid)
        assert frozenset((a.id, b.id)) in ctx.blocked_pairs              # pair never suggested again
        assert ctx.themes[0].feedback_weight == 0.3                     # "off the mark" theme picked less
        assert ctx.themes[0].label == "Choosing what happens"           # renamed now…
        portal.call(repo.replace_clustering, uid, [ClusterInput(label="Auto label",
            centroid=[0.1] * 768, membership_hash="mh-stoic", member_ids=[a.id, b.id])])
        assert portal.call(repo.themes, uid)[0].label == "Choosing what happens"   # …and after re-clustering

        fb = portal.call(repo.reader_feedback, uid)
        assert fb == {"more_of": ["lead"], "less_of": ["questions"],
                      "editor_notes": ["Shorter questions please."], "avg_rating": 4.0}


def test_payload_carries_feedback_only_when_present():
    base = dict(reading_minutes=5, theme="T", anchor={"title": "A", "text": "x"}, fresh=[], connections_found=[])
    assert "reader_feedback" not in manual_payload(**base)
    p = manual_payload(**base, reader_feedback={"more_of": ["lead"], "less_of": [], "editor_notes": []})
    assert p["reader_feedback"]["more_of"] == ["lead"]
    assert callable(build_payload)
