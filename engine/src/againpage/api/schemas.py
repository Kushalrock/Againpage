from pydantic import BaseModel
from againpage.core.models import IssueContent

class IssueResponse(BaseModel):
    id: str
    issue_no: int
    issue_date: str
    reading_min: int
    theme_label: str
    content: IssueContent

class ArchiveItem(BaseModel):
    id: str
    issue_no: int
    date: str
    title: str
    dek: str
    tags: list[str]
    reading_min: int
    active: bool
    favorite: bool
    rating: int | None = None        # from the edition review, if any

class IssueFlagsPatch(BaseModel):
    active: bool | None = None
    favorite: bool | None = None

class IssueFlags(BaseModel):
    id: str
    active: bool
    favorite: bool

class ArchiveGroup(BaseModel):
    label: str
    items: list[ArchiveItem]

class ArchiveResponse(BaseModel):
    groups: list[ArchiveGroup]
    total: int

class SettingsResponse(BaseModel):
    vault_paths: list[str]
    excluded_paths: list[str]
    profile_text: str
    cadence_days: int
    delivery_time: str
    timezone: str
    reading_min: int
    notes_per_issue: int
    provider: str
    ollama_endpoint: str
    embed_model: str
    summary_model: str
    writer_model: str
    writer_prompt: str
    note_expand_prompt: str
    note_expand_words: int
    sync_interval_minutes: int
    vault_note_count: int
    has_openrouter_key: bool = False   # keys are write-only; expose only whether one is saved
    has_ollama_key: bool = False
    engine_version: str = ""
    min_reader_version: str = ""
    # Effective seconds the engine waits for one model call (provider default
    # when unset). Readers wait a little longer than this for AI requests.
    model_timeout_seconds: int = 120

class ProviderTestRequest(BaseModel):
    provider: str
    ollama_endpoint: str
    embed_model: str
    summary_model: str
    writer_model: str

class ProviderTestResult(BaseModel):
    ok: bool
    reachable: bool
    models: dict[str, bool]
    detail: str = ""

class VaultStatus(BaseModel):
    vault_paths: list[str]
    note_count: int
    scanned_at: str

class NoteExpansion(BaseModel):
    title: str
    text: str
    id: str = ""
    model: str = ""
    words: int = 0
    generated_at: str | None = None
    cached: bool = False

class ThemeRef(BaseModel):
    id: str
    label: str

class NoteRef(BaseModel):
    id: str
    title: str

class LibraryNote(BaseModel):
    id: str
    title: str
    vault_path: str
    summary: str
    tags: list[str]
    themes: list[ThemeRef]
    link_count: int
    updated_at: str | None
    featured_issue_no: int | None
    featured_date: str | None
    has_summary: bool
    substantive: bool

class LibraryResponse(BaseModel):
    notes: list[LibraryNote]
    total: int

class NoteDetail(LibraryNote):
    links: list[NoteRef]
    similar: list[NoteRef]

class AppStatus(BaseModel):
    indexed: bool
    theme_count: int
    note_count: int
    issue_count: int
    latest_issue_date: str | None
    next_edition_at: str | None
    delivery_time: str
    cadence_days: int
    active_jobs: list[str] = []   # job types currently queued/running (ingest|cluster|generate)
    synced: int | None = None
    sync_failed: int | None = None
    last_synced_at: str | None = None


class GraphTheme(BaseModel):
    id: str
    label: str
    count: int

class GraphNode(BaseModel):
    id: str
    title: str
    theme_id: str | None
    link_count: int
    updated_at: str | None
    substantive: bool

class GraphEdge(BaseModel):
    a: str
    b: str
    score: float | None = None

class GraphResponse(BaseModel):
    themes: list[GraphTheme]
    nodes: list[GraphNode]
    links: list[GraphEdge]
    similar: list[GraphEdge]


from typing import Literal
from pydantic import Field

class ConnectionVerdict(BaseModel):
    a: str
    b: str
    verdict: Literal["good", "not_really", "knew_it"] | None = None

class ReviewIn(BaseModel):
    rating: int | None = Field(default=None, ge=1, le=5)
    theme_verdict: Literal["spot_on", "partly", "off"] | None = None
    theme_rename: str | None = Field(default=None, max_length=120)
    # section key → 1 (more like this) | -1 (less like this)
    sections: dict[Literal["lead", "connections", "summaries", "questions", "apply", "wildcard", "forgotten"],
                   Literal[-1, 1]] = {}
    connections: list[ConnectionVerdict] = []
    note: str | None = Field(default=None, max_length=2000)

class ReviewOut(ReviewIn):
    issue_id: str
    reviewed: bool
    theme_label: str
    updated_at: str | None = None
