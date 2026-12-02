from __future__ import annotations
from againpage.core.models import SettingsRow, NoteDigest, ProviderHealth
from againpage.providers.base import Provider
from againpage.providers.openrouter import OpenRouterProvider
from againpage.providers.ollama import OllamaProvider

class RoutingProvider(Provider):
    """For 'custom': dispatch each call by model-name prefix (openrouter/… | ollama/…)."""
    def __init__(self, openrouter: OpenRouterProvider, ollama: OllamaProvider):
        self.openrouter = openrouter
        self.ollama = ollama

    def _route(self, model: str) -> tuple[Provider, str]:
        prefix, _, rest = model.partition("/")
        if prefix == "ollama":
            return self.ollama, rest
        if prefix == "openrouter":
            return self.openrouter, rest
        return self.openrouter, model  # default

    async def summarize(self, title, body, *, model):
        p, m = self._route(model); return await p.summarize(title, body, model=m)
    async def embed(self, text, *, model, task="clustering"):
        p, m = self._route(model); return await p.embed(text, model=m, task=task)
    async def generate(self, payload, *, model):
        p, m = self._route(model); return await p.generate(payload, model=m)
    async def expand_note(self, title, body, *, model):
        p, m = self._route(model); return await p.expand_note(title, body, model=m)
    async def health(self, *, models):
        merged: dict[str, bool] = {}
        reachable = False
        for full in models:
            p, m = self._route(full)
            h = await p.health(models=[m])
            merged[full] = h.models.get(m, False)
            reachable = reachable or h.reachable
        return ProviderHealth(ok=bool(models) and all(merged.values()), reachable=reachable, models=merged)

def make_provider(settings: SettingsRow) -> Provider:
    # Keys come from settings (entered via the UI); each provider falls back to
    # its env var when the settings key is empty.
    or_key = settings.openrouter_key or None
    ol_key = settings.ollama_key or None
    prompt_kw = dict(writer_prompt=settings.writer_prompt, note_expand_prompt=settings.note_expand_prompt,
                      note_expand_words=settings.note_expand_words,
                      timeout=getattr(settings, "model_timeout_seconds", None))
    if settings.provider == "ollama":
        return OllamaProvider(settings.ollama_endpoint, api_key=ol_key, **prompt_kw)
    if settings.provider == "custom":
        return RoutingProvider(OpenRouterProvider(or_key, **prompt_kw),
                               OllamaProvider(settings.ollama_endpoint, api_key=ol_key, **prompt_kw))
    return OpenRouterProvider(or_key, **prompt_kw)


MODEL_TIMEOUT_MIN, MODEL_TIMEOUT_MAX = 30, 1800


def effective_model_timeout(settings: SettingsRow) -> int:
    """Seconds the engine waits for one model call under these settings."""
    v = getattr(settings, "model_timeout_seconds", None)
    if v:
        return int(v)
    return 300 if settings.provider == "ollama" else 120


def clamp_model_timeout(v) -> int | None:
    """None/0/'' → provider default; else clamped to [30, 1800] seconds."""
    if v in (None, "", 0, "0"):
        return None
    return max(MODEL_TIMEOUT_MIN, min(MODEL_TIMEOUT_MAX, int(v)))
