from datetime import date, datetime, timezone
from pathlib import Path
from zoneinfo import ZoneInfo
from uuid import UUID
from fastapi import APIRouter, HTTPException
from againpage.storage.repository import Repository
from againpage.core.models import IssueContent, IssueRow, SettingsRow
from againpage.version import ENGINE_VERSION, MIN_READER_VERSION
from againpage.api.schemas import (IssueResponse, ArchiveItem, ArchiveGroup, ArchiveResponse,
    SettingsResponse, ProviderTestRequest, ProviderTestResult, VaultStatus, NoteExpansion,
    IssueFlagsPatch, IssueFlags, LibraryNote, LibraryResponse, NoteDetail, NoteRef, ThemeRef,
    GraphResponse, GraphTheme, GraphNode, GraphEdge, ReviewIn, ReviewOut)
from againpage.queue.queue import Queue
from againpage.providers.factory import make_provider, effective_model_timeout, clamp_model_timeout
import asyncio
import hashlib
import httpx
from againpage.vault.scan import scan_vaults

def make_provider_for_test(req: ProviderTestRequest, *, openrouter_key=None, ollama_key=None):
    # Use the saved keys (entered via the UI); a SettingsRow-lite carries the rest.
    return make_provider(SettingsRow(user_id=None, vault_paths=[], excluded_paths=[],
        profile_text=None, cadence_days=1, delivery_time=None, reading_min=5, notes_per_issue=3,
        provider=req.provider, ollama_endpoint=req.ollama_endpoint,
        embed_model=req.embed_model, summary_model=req.summary_model, writer_model=req.writer_model,
        openrouter_key=openrouter_key, ollama_key=ollama_key))

def _settings_response(s, count: int) -> SettingsResponse:
    return SettingsResponse(vault_paths=s.vault_paths, excluded_paths=s.excluded_paths,
        profile_text=s.profile_text or "", cadence_days=s.cadence_days,
        delivery_time=s.delivery_time.strftime("%H:%M") if s.delivery_time else "07:00",
        timezone=s.timezone or "UTC",
        reading_min=s.reading_min, notes_per_issue=s.notes_per_issue, provider=s.provider,
        ollama_endpoint=s.ollama_endpoint, embed_model=s.embed_model or "",
        summary_model=s.summary_model or "", writer_model=s.writer_model or "",
        writer_prompt=s.writer_prompt or "", note_expand_prompt=s.note_expand_prompt or "",
        note_expand_words=s.note_expand_words,
        sync_interval_minutes=s.sync_interval_minutes,
        vault_note_count=count,
        has_openrouter_key=bool(s.openrouter_key), has_ollama_key=bool(s.ollama_key),
        engine_version=ENGINE_VERSION, min_reader_version=MIN_READER_VERSION,
        model_timeout_seconds=effective_model_timeout(s))

def _count(s) -> int:
    if not s.vault_paths:
        return 0
    try:
        return len(scan_vaults(s.vault_paths, excluded=s.excluded_paths))
    except OSError:
        return 0

def _to_response(row: IssueRow) -> IssueResponse:
    return IssueResponse(
        id=str(row.id), issue_no=row.issue_no or 0, issue_date=row.issue_date.isoformat(),
        reading_min=row.reading_min, theme_label=row.theme_label or "",
        content=IssueContent(**row.content))

def _group_label(d: date, today: date) -> str:
    if (today - d).days < 7:
        return "This week"
    return f"Earlier in {d.strftime('%B')}"

def deadline_for(s) -> float:
    """Total seconds a summary request waits before answering 'still writing'."""
    return float(effective_model_timeout(s))


def make_router(repo: Repository, queue: Queue | None = None) -> APIRouter:
    r = APIRouter()
    inflight: dict[tuple, asyncio.Task] = {}   # note summaries being generated right now

    @r.get("/health")
    async def health():
        return {"status": "ok"}

    @r.post("/trigger")
    async def trigger():
        if queue is None:
            raise HTTPException(503, "queue unavailable")
        # Don't queue a second edition while one is already queued or composing
        # (manual click during an auto or manual generation) — it would waste a
        # provider call and race to insert a duplicate issue.
        if "generate" in await queue.active_types():
            raise HTTPException(409, "an edition is already being composed")
        job_id = await queue.enqueue("generate", {})
        return {"job_id": str(job_id)}

    @r.get("/issues/today")
    async def today():
        uid = await repo.ensure_local_user()
        row = await repo.latest_issue(uid)
        if not row:
            raise HTTPException(404, "no issue yet")
        return _to_response(row)

    def _review_out(row, saved: dict | None) -> ReviewOut:
        base = dict(issue_id=str(row.id), theme_label=row.theme_label or "", reviewed=saved is not None)
        if not saved:
            return ReviewOut(**base)
        return ReviewOut(**base, rating=saved["rating"], theme_verdict=saved["theme_verdict"],
            theme_rename=saved["theme_rename"], sections=saved["sections"] or {},
            connections=saved["connections"] or [], note=saved["note"],
            updated_at=saved["updated_at"].isoformat())

    @r.get("/issues/{issue_id}/review", response_model=ReviewOut)
    async def get_review(issue_id: UUID):
        row = await repo.get_issue(issue_id)
        if not row:
            raise HTTPException(404, "not found")
        return _review_out(row, await repo.get_review(issue_id))

    @r.put("/issues/{issue_id}/review", response_model=ReviewOut)
    async def put_review(issue_id: UUID, body: ReviewIn):
        """Save the reader's review of an edition. Its theme verdict/rename,
        connection verdicts and section thumbs steer future editions."""
        uid = await repo.ensure_local_user()
        row = await repo.get_issue(issue_id)
        if not row:
            raise HTTPException(404, "not found")
        saved = await repo.save_review(uid, row, body.model_dump())
        return _review_out(row, saved)

    @r.get("/issues/{issue_id}")
    async def get_one(issue_id: UUID):
        row = await repo.get_issue(issue_id)
        if not row:
            raise HTTPException(404, "not found")
        return _to_response(row)

    @r.patch("/issues/{issue_id}")
    async def set_issue_flags(issue_id: UUID, patch: IssueFlagsPatch) -> IssueFlags:
        row = await repo.set_issue_flags(issue_id, active=patch.active, favorite=patch.favorite)
        if row is None:
            raise HTTPException(404, "issue not found")
        return IssueFlags(id=str(row.id), active=row.active, favorite=row.favorite)

    @r.get("/issues")
    async def archive():
        uid = await repo.ensure_local_user()
        rows = await repo.list_issues(uid)
        ratings = await repo.review_ratings(uid)
        today_d = rows[0].issue_date if rows else date.today()
        groups: dict[str, list[ArchiveItem]] = {}
        for row in rows:
            c = IssueContent(**row.content)
            item = ArchiveItem(
                id=str(row.id), issue_no=row.issue_no or 0, date=row.issue_date.isoformat(),
                title=c.title, dek=c.standfirst, tags=[], reading_min=row.reading_min,
                active=row.active, favorite=row.favorite, rating=ratings.get(row.id))
            groups.setdefault(_group_label(row.issue_date, today_d), []).append(item)
        return ArchiveResponse(
            groups=[ArchiveGroup(label=k, items=v) for k, v in groups.items()],
            total=len(rows))

    @r.get("/settings")
    async def get_settings():
        uid = await repo.ensure_local_user()
        s = await repo.get_settings(uid)
        return _settings_response(s, _count(s))

    @r.put("/settings")
    async def put_settings(patch: dict):
        uid = await repo.ensure_local_user()
        if "timezone" in patch:
            try:
                ZoneInfo(str(patch["timezone"]))
            except Exception:  # noqa: BLE001
                raise HTTPException(422, f"unknown timezone: {patch['timezone']!r}")
        if "sync_interval_minutes" in patch:
            from againpage.scheduler.sync import clamp_sync_interval
            patch = {**patch, "sync_interval_minutes": clamp_sync_interval(patch["sync_interval_minutes"])}
        if "model_timeout_seconds" in patch:
            try:
                patch = {**patch, "model_timeout_seconds": clamp_model_timeout(patch["model_timeout_seconds"])}
            except (TypeError, ValueError):
                raise HTTPException(422, "model_timeout_seconds must be a number of seconds")
        s = await repo.upsert_settings(uid, patch)
        return _settings_response(s, _count(s))

    @r.post("/provider/test")
    async def provider_test(req: ProviderTestRequest):
        s = await repo.get_settings(await repo.ensure_local_user())
        provider = make_provider_for_test(req, openrouter_key=(s.openrouter_key if s else None),
                                          ollama_key=(s.ollama_key if s else None))
        models = sorted({m for m in [req.embed_model, req.summary_model, req.writer_model] if m})
        h = await provider.health(models=models)
        return ProviderTestResult(ok=h.ok, reachable=h.reachable, models=h.models, detail=h.detail)

    @r.get("/prompts/defaults")
    async def prompt_defaults():
        from againpage.generation import prompts
        return {"writer": prompts.WRITER_VOICE, "note_expand": prompts.NOTE_EXPAND_VOICE}

    @r.get("/vault/status")
    async def vault_status():
        uid = await repo.ensure_local_user()
        s = await repo.get_settings(uid)
        return VaultStatus(vault_paths=s.vault_paths, note_count=_count(s),
            scanned_at=datetime.now(timezone.utc).isoformat())

    async def _expand(note, s, *, force: bool) -> NoteExpansion:
        """The saved long summary when still valid, else a fresh one (saved)."""
        model = s.summary_model or ""
        words = s.note_expand_words
        prompt_hash = hashlib.sha256((s.note_expand_prompt or "").encode()).hexdigest()[:16]
        saved = await repo.get_expansion(note.id)
        if (saved and not force and saved["content_hash"] == note.content_hash
                and saved["model"] == model and saved["words"] == words
                and saved["prompt_hash"] == prompt_hash):
            return NoteExpansion(id=str(note.id), title=note.title, text=saved["text"], model=model,
                words=words, generated_at=saved["created_at"].isoformat(), cached=True)
        try:
            body = Path(note.vault_path).read_text(encoding="utf-8", errors="replace")
        except OSError:
            body = note.summary or ""     # file moved/unavailable → expand from the stored summary

        async def generate_and_save() -> dict:
            text = await make_provider(s).expand_note(note.title, body, model=model)
            return await repo.save_expansion(note.id, content_hash=note.content_hash, model=model,
                words=words, prompt_hash=prompt_hash, text=text)

        # One generation per note at a time; a repeat tap joins the running one.
        key = (note.id, note.content_hash, model, words, prompt_hash)
        task = inflight.get(key)
        if task is None or (force and task.done()):
            task = asyncio.create_task(generate_and_save())
            inflight[key] = task
            task.add_done_callback(lambda t, k=key: inflight.pop(k, None) if inflight.get(k) is t else None)
        deadline = effective_model_timeout(s)
        try:
            # The provider's HTTP timeout is per read (slow models keep the
            # connection alive), so enforce a TOTAL deadline here. On expiry the
            # generation keeps running in the background and is saved when done.
            row = await asyncio.wait_for(asyncio.shield(task), timeout=deadline_for(s))
        except asyncio.TimeoutError:
            raise HTTPException(504, f"The summary model is still writing after {deadline} s. It will be saved "
                                     "when it finishes — open this note again in a minute, or raise the AI "
                                     "generation timeout in Settings.")
        except httpx.TimeoutException:
            raise HTTPException(504, f"The summary model stopped responding (no reply within {deadline} s). "
                                     "Try again, or pick a faster summary model in Settings.")
        except httpx.HTTPStatusError as e:
            raise HTTPException(502, str(e)[:300])
        except httpx.HTTPError as e:
            raise HTTPException(502, f"Couldn't reach the model provider: {e}"[:300])
        return NoteExpansion(id=str(note.id), title=note.title, text=row["text"], model=model, words=words,
            generated_at=row["created_at"].isoformat(), cached=False)

    async def _note_or_404(uid, note_id: str):
        try:
            nid = UUID(note_id)
        except ValueError:
            raise HTTPException(404, "note not found")
        note = await repo.note_by_id(uid, nid)
        if not note:
            raise HTTPException(404, "note not found")
        return note

    def _library_note(r: dict) -> LibraryNote:
        return LibraryNote(id=str(r["id"]), title=r["title"], vault_path=r["vault_path"],
            summary=r["summary"] or "", tags=list(r["tags"] or []),
            themes=[ThemeRef(id=str(t["id"]), label=t["label"]) for t in r["themes"]],
            link_count=int(r["link_count"]),
            updated_at=r["updated_at"].isoformat() if r["updated_at"] else None,
            featured_issue_no=r["featured_issue_no"],
            featured_date=r["featured_date"].isoformat() if r["featured_date"] else None,
            has_summary=bool(r["has_summary"]), substantive=bool(r["substantive"]))

    @r.get("/notes/expand")
    async def expand_note(title: str, force: bool = False):
        """Long standalone summary of one note referenced BY TITLE (editions
        reference notes by title). Saved and reused; `force` regenerates."""
        uid = await repo.ensure_local_user()
        note = await repo.note_by_title(uid, title)
        if not note:
            raise HTTPException(404, "note not found")
        return await _expand(note, await repo.get_settings(uid), force=force)

    @r.get("/notes", response_model=LibraryResponse)
    async def library():
        """Every note in the vault folders, for the Library."""
        uid = await repo.ensure_local_user()
        notes = [_library_note(r) for r in await repo.library(uid)]
        return LibraryResponse(notes=notes, total=len(notes))

    @r.get("/graph", response_model=GraphResponse)
    async def graph():
        """The Map: themes, notes (with primary theme), wikilinks, and
        similar-but-never-linked pairs."""
        uid = await repo.ensure_local_user()
        g = await repo.graph(uid)
        return GraphResponse(
            themes=[GraphTheme(id=str(t["id"]), label=t["label"], count=int(t["count"])) for t in g["themes"]],
            nodes=[GraphNode(id=str(n["id"]), title=n["title"],
                theme_id=str(n["theme_id"]) if n["theme_id"] else None, link_count=int(n["link_count"]),
                updated_at=n["updated_at"].isoformat() if n["updated_at"] else None,
                substantive=bool(n["substantive"])) for n in g["nodes"]],
            links=[GraphEdge(a=str(e["a"]), b=str(e["b"])) for e in g["links"]],
            similar=[GraphEdge(a=str(e["a"]), b=str(e["b"]), score=e["score"]) for e in g["similar"]])

    @r.get("/notes/{note_id}", response_model=NoteDetail)
    async def note_detail(note_id: str):
        """One note: Library fields + its wikilinks + similar notes never linked."""
        uid = await repo.ensure_local_user()
        note = await _note_or_404(uid, note_id)
        row = next((r for r in await repo.library(uid) if r["id"] == note.id), None)
        if row is None:
            raise HTTPException(404, "note not found")
        links = await repo.note_links(note.id)
        linked = {l["id"] for l in links}
        similar: list[NoteRef] = []
        if note.embedding:
            near = await repo.nearest_notes(note.embedding, limit=8, exclude=[note.id, *linked])
            similar = [NoteRef(id=str(n.note_id), title=n.title) for n in near[:3]]
        return NoteDetail(**_library_note(row).model_dump(),
            links=[NoteRef(id=str(l["id"]), title=l["title"]) for l in links], similar=similar)

    @r.get("/notes/{note_id}/expand", response_model=NoteExpansion)
    async def expand_note_by_id(note_id: str, force: bool = False):
        uid = await repo.ensure_local_user()
        note = await _note_or_404(uid, note_id)
        return await _expand(note, await repo.get_settings(uid), force=force)

    from againpage.api.schemas import AppStatus
    from againpage.scheduler.scheduler import Scheduler

    @r.post("/reindex")
    async def reindex(force: bool = False):
        if queue is None:
            raise HTTPException(503, "queue unavailable")
        uid = await repo.ensure_local_user()
        s = await repo.get_settings(uid)
        if not s or not s.vault_paths:
            raise HTTPException(409, "no notes folder set")
        # force=true re-processes every note even if unchanged (used after a
        # summary/embedding model change).
        job_id = await queue.enqueue("ingest", {"force": True} if force else {})
        return {"job_id": str(job_id)}

    @r.post("/jobs/cancel")
    async def cancel_jobs(type: str):
        if queue is None:
            raise HTTPException(503, "queue unavailable")
        return {"cancelled": await queue.cancel(type)}

    @r.get("/status")
    async def status():
        uid = await repo.ensure_local_user()
        s = await repo.get_settings(uid)
        themes = await repo.themes(uid)
        notes = await repo.active_notes(uid)
        issues = await repo.list_issues(uid)
        ss = await repo.get_sync_state(uid)
        indexed = len(themes) > 0
        latest = issues[0] if issues else None
        next_edition_at = None
        if indexed and s and s.delivery_time:
            nd = Scheduler(repo, queue).next_due(
                s, now=datetime.now(timezone.utc), last_issue_date=(latest.issue_date if latest else None))
            next_edition_at = nd.isoformat()
        return AppStatus(
            indexed=indexed, theme_count=len(themes), note_count=len(notes), issue_count=len(issues),
            latest_issue_date=(latest.issue_date.isoformat() if latest else None),
            next_edition_at=next_edition_at,
            delivery_time=(s.delivery_time.strftime("%H:%M") if s and s.delivery_time else "07:00"),
            cadence_days=(s.cadence_days if s else 1),
            active_jobs=(await queue.active_types() if queue else []),
            synced=(ss["synced"] if ss else None),
            sync_failed=(ss["failed"] if ss else None),
            last_synced_at=(ss["last_synced_at"].isoformat() if ss and ss["last_synced_at"] else None))

    return r
