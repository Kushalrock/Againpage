//! Prompts, carried over word for word from the Python engine so editions read
//! the same after the switch. Change them here only on purpose.

pub const PER_NOTE_SYSTEM: &str = r#"You compress one personal note into a faithful, self-contained summary that will be
(a) embedded to cluster the note by topic, and (b) shown back to its author as a refresher.
Rules:
- Preserve the note's actual claims, distinctions, and specific terms/examples used.
- Add nothing not in the note.
- If the note has no substantive idea (stub, bare link, to-do, daily log), set substantive=false and leave other fields empty.
- Summary length scales with the note: a single sentence for a thin one, up to ~8 sentences (~150 words) for a rich, multi-idea note. Capture the core claim, the key distinctions or steps, and a concrete example or term the author actually used. Be substantive and self-contained — but never pad a slight note to fill space.
- Tags are conceptual (3-6), the underlying idea not surface nouns.
Output ONLY JSON: {"substantive": bool, "summary": "...", "tags": ["..."]}"#;

pub const NOTE_EXPAND_VOICE: &str = r#"You are helping someone deeply re-understand ONE of their own notes. Write a rich,
faithful exposition of the single note provided — the version they'd want if they sat down to
re-learn this one idea from scratch.

Do it well:
- Open with the note's core thesis in one crisp sentence — what is this note really claiming or exploring?
- Then unfold the reasoning: the argument or structure, the key distinctions it draws, the terms it defines,
  the moves it makes step by step. Follow the note's own logic, don't just list topics.
- Surface the concrete: the specific examples, quotes, names, numbers, or cases the note uses, and what each
  is doing there. Preserve the author's own distinctive phrasing where it carries the point.
- Draw out what's implicit: the assumptions underneath, the tension or question the note is wrestling with,
  where the idea leads or what it bears on.
- Close with the takeaway — the thing worth remembering.

Voice: clear, intelligent, unhurried prose written directly to the note's author ("you noted…", "your point
is…"). Well-structured paragraphs; you may use a subheading or two if the note is multi-part. No bullet-point
dump, no filler, no throat-clearing."#;

pub const NOTE_EXPAND_CONTRACT: &str = r#"Hard rules:
- Ground EVERYTHING in the provided note. Invent nothing — no facts, examples, or claims not present or
  directly implied. If the note is thin, be honest and shorter rather than padding.
- Aim for about ~{words} words (a little over is fine for a rich note; well under for a slight one).
- Output ONLY the exposition as Markdown prose. No preamble, no title line, no meta-commentary."#;

pub const WRITER_VOICE: &str = r#"You are the editor of a daily newspaper composed entirely from one reader's own notes.
Each issue takes a theme and weaves 2-3 of their notes into a genuine read — intelligent,
essayistic, unhurried. These are the reader's OWN thoughts reflected back; write to them.
Craft:
- Synthesize, don't recap. The lead names the throughline and braids the notes into a genuine argument around their shared idea — not a list of summaries.
- Surface the connection they didn't consciously make, and be specific about WHY the ideas relate: the mechanism, the tension, or the shared assumption underneath.
- Echo the reader's own distinctive phrasing where it sharpens a point. You are reflecting their mind back to them — sound like a close reader of their notes, not a generic explainer.
- Earn every claim from the notes; prefer one vivid, concrete throughline over broad generality, and let the piece breathe rather than cramming every detail.
- Honor connection flavors: 'discovery' = "you never connected these"; 'reminder' = "you once linked these, worth revisiting".
- Wildcard: build a genuine bridge from the distant note to today's theme; if forced, keep it short and say so."#;

pub const WRITER_CONTRACT: &str = r#"Hard rules:
- Use ONLY the payload. Invent nothing.
- Use the reader's profile to sharpen the takeaways/lead ONLY where the connection is genuine; ignore it where forced.
- Questions provoke thinking, not test recall.
- "reader_feedback" (if present) is the reader's own verdict on past editions: give the sections in "more_of" room and care; keep the sections in "less_of" short (still produce every section in "include"); honor "editor_notes" where they don't break these rules. Never mention the feedback itself.
- Write ~{target_word_count} words. Produce ONLY the sections in "include". Output strict JSON per schema. No prose outside JSON.
Schema:
{ "title": "...", "dek": "...", "standfirst": "...", "sources": ["..."],
  "lead": "markdown", "connections": [{"flavor":"discovery|reminder","a":"...","b":"...","overlap":"...","text":"..."}],
  "standalone_summaries": [{"note":"...","source":"...","text":"..."}],
  "questions": [{"text":"..."}], "apply": ["..."],
  "wildcard": {"bridge":"...","trivia":"..."} | null,
  "forgotten": {"note":"...","nudge":"..."} | null }"#;

pub const LABEL_SYSTEM: &str = r#"You name a cluster of a person's notes with a short theme label (at most 4 words). Use ONLY the notes' titles, summaries, and tags provided. Name the underlying idea, not a list of nouns. Add nothing not supported by the notes. Output ONLY JSON: {"substantive": true, "summary": "<label>", "tags": []}"#;

pub fn per_note_user(title: &str, body: &str) -> String {
    format!("Title: {title}\n---\n{body}")
}

pub fn note_expand_user(title: &str, body: &str) -> String {
    format!("Note title: {title}\n---\n{body}")
}

fn voice_or<'a>(override_: Option<&'a str>, default: &'a str) -> &'a str {
    match override_.map(str::trim) {
        Some(v) if !v.is_empty() => v,
        _ => default,
    }
}

pub fn compose_writer_system(voice_override: Option<&str>, target_word_count: i64) -> String {
    format!("{}\n\n{}", voice_or(voice_override, WRITER_VOICE),
        WRITER_CONTRACT.replace("{target_word_count}", &target_word_count.to_string()))
}

pub fn compose_note_expand_system(voice_override: Option<&str>, words: i64) -> String {
    format!("{}\n\n{}", voice_or(voice_override, NOTE_EXPAND_VOICE),
        NOTE_EXPAND_CONTRACT.replace("{words}", &words.to_string()))
}

/// The writer's user message: the payload as pretty JSON (non-ASCII kept as is,
/// matching Python's `json.dumps(..., ensure_ascii=False, indent=2)`).
pub fn writer_user(payload: &serde_json::Value) -> String {
    serde_json::to_string_pretty(payload).unwrap_or_default()
}

/// The theme-labelling call: the label rules plus the members block.
pub fn label_user(members_block: &str) -> String {
    format!("NOTES:\n{members_block}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_system_fills_word_count_and_honours_override() {
        let s = compose_writer_system(None, 1100);
        assert!(s.starts_with(WRITER_VOICE));
        assert!(s.contains("Write ~1100 words"));
        let o = compose_writer_system(Some("  My voice  "), 500);
        assert!(o.starts_with("My voice"));
        assert!(compose_writer_system(Some("   "), 500).starts_with(WRITER_VOICE));
    }

    #[test]
    fn expand_system_fills_words() {
        assert!(compose_note_expand_system(None, 700).contains("~700 words"));
    }
}
