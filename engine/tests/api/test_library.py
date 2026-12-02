import os
import httpx
import respx
from anyio.from_thread import start_blocking_portal
from fastapi.testclient import TestClient
from againpage.storage import db, migrate
from againpage.storage.repository import Repository
from againpage.core.models import NewNote, LinkEdge, ClusterInput
from againpage.api.app import create_app

CHAT = "https://openrouter.ai/api/v1/chat/completions"


def _vec(i: int) -> list[float]:
    v = [0.0] * 768
    v[i] = 1.0
    v[0] += 0.5          # all share a component, so similarity ordering is deterministic
    return v


async def _prep():
    pool = db.make_pool(os.environ.get("DATABASE_URL", db.DEFAULT_DSN))
    async with pool.connection() as conn:
        await conn.execute("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
    await migrate.apply(pool)
    repo = Repository(pool)
    uid = await repo.ensure_local_user()
    mk = lambda path, title, i, sub=True: repo.upsert_note(NewNote(user_id=uid, vault_path=path,
        title=title, content_hash=f"h-{title}", substantive=sub, summary=f"{title} in a line",
        tags=["t"], embedding=_vec(i)))
    a = await mk("/nope/a.md", "Amor Fati", 1)
    b = await mk("/nope/b.md", "Dichotomy of Control", 2)
    c = await mk("/nope/c.md", "Zettelkasten", 3)
    await mk("/nope/d.md", "Scratch", 4, sub=False)          # non-substantive still listed
    await repo.replace_links(a.id, [LinkEdge(dst_vault_path="/nope/b.md")])
    await repo.replace_clustering(uid, [ClusterInput(label="Stoicism", centroid=_vec(1),
        membership_hash="m", member_ids=[a.id, b.id])])
    await repo.upsert_settings(uid, {"summary_model": "openai/gpt-4o-mini"})
    return repo, uid, {"a": a, "b": b, "c": c}


def _client(portal, repo):
    client = TestClient(create_app(repo))
    client.portal = portal
    return client


def test_library_lists_every_active_note_with_themes_and_links():
    with start_blocking_portal() as portal:
        repo, _, ids = portal.call(_prep)
        r = _client(portal, repo).get("/notes")
        assert r.status_code == 200
        body = r.json()
        assert body["total"] == 4
        by = {n["title"]: n for n in body["notes"]}
        assert [n["title"] for n in body["notes"]] == ["Amor Fati", "Dichotomy of Control", "Scratch", "Zettelkasten"]
        assert by["Amor Fati"]["themes"] == [{"id": by["Amor Fati"]["themes"][0]["id"], "label": "Stoicism"}]
        assert by["Amor Fati"]["link_count"] == 1 and by["Dichotomy of Control"]["link_count"] == 1
        assert by["Zettelkasten"]["link_count"] == 0 and by["Zettelkasten"]["themes"] == []
        assert by["Scratch"]["substantive"] is False
        assert by["Amor Fati"]["featured_issue_no"] is None and by["Amor Fati"]["has_summary"] is False


def test_note_detail_has_links_both_ways_and_unlinked_similar():
    with start_blocking_portal() as portal:
        repo, _, ids = portal.call(_prep)
        client = _client(portal, repo)
        d = client.get(f"/notes/{ids['b'].id}").json()           # b is linked FROM a
        assert [l["title"] for l in d["links"]] == ["Amor Fati"]
        assert "Amor Fati" not in [s["title"] for s in d["similar"]]
        assert "Zettelkasten" in [s["title"] for s in d["similar"]]
        assert client.get("/notes/not-a-uuid").status_code == 404
        assert client.get("/notes/00000000-0000-0000-0000-000000000000").status_code == 404


@respx.mock
def test_expand_is_saved_reused_and_force_regenerates():
    route = respx.post(CHAT).mock(side_effect=[
        httpx.Response(200, json={"choices": [{"message": {"content": "First take."}}]}),
        httpx.Response(200, json={"choices": [{"message": {"content": "Second take."}}]}),
        httpx.Response(200, json={"choices": [{"message": {"content": "Third take."}}]}),
    ])
    with start_blocking_portal() as portal:
        repo, uid, ids = portal.call(_prep)
        client = _client(portal, repo)
        nid = ids["a"].id
        r1 = client.get(f"/notes/{nid}/expand").json()
        assert r1["text"] == "First take." and r1["cached"] is False and r1["id"] == str(nid)
        r2 = client.get(f"/notes/{nid}/expand").json()
        assert r2["text"] == "First take." and r2["cached"] is True
        # the title route shares the same saved summary
        assert client.get("/notes/expand", params={"title": "Amor Fati"}).json()["cached"] is True
        assert route.call_count == 1
        assert client.get("/notes").json()["notes"][0]["has_summary"] is True
        r3 = client.get(f"/notes/{nid}/expand", params={"force": "true"}).json()
        assert r3["text"] == "Second take." and r3["cached"] is False
        # changing the word count invalidates the saved summary
        portal.call(repo.upsert_settings, uid, {"note_expand_words": 300})
        r4 = client.get(f"/notes/{nid}/expand").json()
        assert r4["text"] == "Third take." and r4["words"] == 300
        assert route.call_count == 3


@respx.mock
def test_expand_timeout_is_a_504_with_a_readable_detail():
    respx.post(CHAT).mock(side_effect=httpx.ReadTimeout("slow"))
    with start_blocking_portal() as portal:
        repo, _, ids = portal.call(_prep)
        r = _client(portal, repo).get(f"/notes/{ids['a'].id}/expand")
        assert r.status_code == 504
        assert "no reply within 120 s" in r.json()["detail"]


def test_model_timeout_setting_defaults_clamps_and_resets():
    with start_blocking_portal() as portal:
        repo, _, _ = portal.call(_prep)
        client = _client(portal, repo)
        assert client.get("/settings").json()["model_timeout_seconds"] == 120
        assert client.put("/settings", json={"model_timeout_seconds": 5}).json()["model_timeout_seconds"] == 30
        assert client.put("/settings", json={"model_timeout_seconds": 300}).json()["model_timeout_seconds"] == 300
        assert client.put("/settings", json={"model_timeout_seconds": 99999}).json()["model_timeout_seconds"] == 1800
        assert client.put("/settings", json={"model_timeout_seconds": None}).json()["model_timeout_seconds"] == 120
        assert client.put("/settings", json={"provider": "ollama"}).json()["model_timeout_seconds"] == 300
        assert client.put("/settings", json={"model_timeout_seconds": "abc"}).status_code == 422


def test_slow_model_hits_total_deadline_then_the_summary_is_saved(monkeypatch):
    import asyncio
    from againpage.api import routes

    class Slow:
        calls = 0
        async def expand_note(self, title, body, *, model):
            Slow.calls += 1
            await asyncio.sleep(0.4)
            return "Worth the wait."

    monkeypatch.setattr(routes, "make_provider", lambda s: Slow())
    monkeypatch.setattr(routes, "deadline_for", lambda s: 0.1)
    with start_blocking_portal() as portal:
        repo, _, ids = portal.call(_prep)
        client = _client(portal, repo)
        url = f"/notes/{ids['a'].id}/expand"
        r1 = client.get(url)
        assert r1.status_code == 504 and "still writing" in r1.json()["detail"]
        r2 = client.get(url)                       # joins the same running generation
        assert r2.status_code == 504
        portal.call(asyncio.sleep, 0.5)            # let the background generation finish
        r3 = client.get(url).json()
        assert r3["text"] == "Worth the wait." and r3["cached"] is True
        assert Slow.calls == 1


def test_graph_has_themes_nodes_links_and_unlinked_similar_pairs():
    with start_blocking_portal() as portal:
        repo, _, ids = portal.call(_prep)
        g = _client(portal, repo).get("/graph").json()
        assert [t["label"] for t in g["themes"]] == ["Stoicism"] and g["themes"][0]["count"] == 2
        by_title = {n["title"]: n for n in g["nodes"]}
        assert len(g["nodes"]) == 4
        assert by_title["Amor Fati"]["theme_id"] == g["themes"][0]["id"]
        assert by_title["Zettelkasten"]["theme_id"] is None
        a, b, c = (str(ids[k].id) for k in "abc")
        assert [{x["a"], x["b"]} for x in g["links"]] == [{a, b}]
        pairs = [{x["a"], x["b"]} for x in g["similar"]]
        assert {a, b} not in pairs                      # linked pairs are never "similar, never linked"
        assert {a, c} in pairs or {b, c} in pairs
        assert all(len(p) == 2 for p in pairs) and len(pairs) == len({frozenset(p) for p in pairs})
        scratch = by_title["Scratch"]["id"]             # non-substantive: on the map, never in similar
        assert all(scratch not in p for p in pairs)
