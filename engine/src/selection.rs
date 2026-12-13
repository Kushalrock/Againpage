//! Choosing an edition's notes. Pure maths plus a seeded random number
//! generator, no AI. Same five stages as the Python engine, with rotation:
//! notes and themes shown recently are pushed back, so one central note can't
//! lead edition after edition (the "The Prince" problem). Every pick carries a
//! plain-language reason the reader can show.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use rand::Rng;
use uuid::Uuid;

use crate::cluster::{cosine, centroid};
use crate::db::{ordered, LinkRow};
use crate::models::{Note, Reason};

// Stage 1 (theme) weights
const W_THEME_RECENCY: f64 = 1.0;
const W_THEME_UNSURFACED: f64 = 1.2;
// Stage 2 (fresh) weights
const W_FRESH_NEW: f64 = 1.5;
const W_FRESH_REL: f64 = 1.0;
const W_FRESH_STALE: f64 = 0.6;
/// A note is "due" again this many days after it was last shown.
pub const REVIEW_INTERVAL_DAYS: f64 = 21.0;
/// How strongly a recently shown note is pushed down among connections.
const CONNECTION_RECENCY_PENALTY: f64 = 0.25;

#[derive(Debug, Clone)]
pub struct ThemeCtx {
    pub id: Uuid,
    pub label: String,
    pub centroid: Vec<f32>,
    pub last_visited: Option<DateTime<Utc>>,
    pub member_ids: Vec<Uuid>,
    /// From edition reviews: off 0.3 · partly 0.7 · spot on 1.15.
    pub feedback_weight: f64,
}

pub struct Context {
    pub themes: Vec<ThemeCtx>,
    pub notes: HashMap<Uuid, Note>,
    /// Last date each note appeared in an edition.
    pub last_shown: HashMap<Uuid, NaiveDate>,
    pub links: Vec<LinkRow>,
    pub notes_per_issue: usize,
    /// Pairs the reader said don't belong together (or already knew).
    pub blocked_pairs: HashSet<(Uuid, Uuid)>,
}

#[derive(Debug, Clone)]
pub struct Picked {
    pub id: Uuid,
    pub title: String,
    pub vault_path: String,
    pub summary: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PickedConnection {
    pub note: Picked,
    pub base: Uuid,
    pub flavor: &'static str, // discovery | reminder
    pub why: String,
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub theme_id: Uuid,
    pub theme_label: String,
    pub anchor: Picked,
    pub fresh: Vec<Picked>,
    pub connections: Vec<PickedConnection>,
    pub wildcard: Option<Picked>,
    pub wildcard_from: Option<String>,
    pub forgotten: Option<Picked>,
    /// (note, role, theme angle) to record as seen-history.
    pub records: Vec<(Uuid, String, Option<String>)>,
    pub reasons: Vec<Reason>,
}

fn days_between(a: NaiveDate, b: NaiveDate) -> f64 {
    (b - a).num_days().abs() as f64
}

/// 0..1, higher the longer since the theme was visited (half-life 30 days).
fn recency_decay(last: Option<DateTime<Utc>>, today: NaiveDate) -> f64 {
    match last {
        None => 1.0,
        Some(d) => 1.0 - 0.5f64.powf(days_between(d.date_naive(), today) / 30.0),
    }
}

/// A theme visited in the last day or two sits out; then it recovers over
/// `cool_days` days. This is what rotates themes.
fn theme_cooldown(last: Option<DateTime<Utc>>, today: NaiveDate, cool_days: f64) -> f64 {
    match last {
        None => 1.0,
        Some(d) => {
            let days = days_between(d.date_naive(), today);
            if days < 1.5 {
                0.05
            } else {
                (days / cool_days).min(1.0)
            }
        }
    }
}

/// ≥0, grows as a note drifts past its review interval. Never shown → 1.
fn staleness(last: Option<NaiveDate>, today: NaiveDate) -> f64 {
    match last {
        None => 1.0,
        Some(d) => days_between(d, today) / REVIEW_INTERVAL_DAYS,
    }
}

/// 0..1: how "ready to be shown again" a note is. Never shown → 1; shown
/// today → 0; back to 1 after the review interval.
fn freshness(last: Option<NaiveDate>, today: NaiveDate) -> f64 {
    staleness(last, today).min(1.0)
}

/// Link flavour and penalty: a link touched in the last 30 days is excluded
/// (you know it); an older one is a "reminder" with a penalty that fades.
fn link_penalty(link: &LinkRow, cand_updated: Option<DateTime<Utc>>, today: NaiveDate) -> Option<(f64, &'static str)> {
    let recent = [link.last_seen_at, cand_updated].into_iter().flatten().max();
    if let Some(r) = recent {
        if days_between(r.date_naive(), today) <= 30.0 {
            return None;
        }
    }
    let since = link.created_at.or(link.last_seen_at).map(|d| days_between(d.date_naive(), today)).unwrap_or(0.0);
    Some(((0.5 * 0.5f64.powf(since / 180.0)).max(0.05), "reminder"))
}

fn weighted_pick<T: Clone, R: Rng>(items: &[(T, f64)], rng: &mut R) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let total: f64 = items.iter().map(|(_, w)| w.max(0.0)).sum();
    if total <= 0.0 {
        return Some(items[rng.random_range(0..items.len())].0.clone());
    }
    let mut r = rng.random::<f64>() * total;
    for (it, w) in items {
        r -= w.max(0.0);
        if r <= 0.0 {
            return Some(it.clone());
        }
    }
    items.last().map(|(t, _)| t.clone())
}

fn shown_phrase(last: Option<NaiveDate>, today: NaiveDate) -> String {
    match last {
        None => "never in an edition before".into(),
        Some(d) => match (today - d).num_days() {
            0 => "in an edition earlier today".into(),
            1 => "last in an edition yesterday".into(),
            n => format!("last in an edition {n} days ago"),
        },
    }
}

fn picked(n: &Note) -> Picked {
    Picked { id: n.id, title: n.title.clone(), vault_path: n.vault_path.clone(), summary: n.summary.clone() }
}

pub fn select<R: Rng>(ctx: &Context, today: NaiveDate, rng: &mut R) -> Option<Selection> {
    let last = |id: &Uuid| ctx.last_shown.get(id).copied();
    let emb = |id: &Uuid| ctx.notes.get(id).and_then(|n| n.embedding.as_deref());
    let npi = ctx.notes_per_issue.max(2);

    // ---- Stage 1: the theme ----------------------------------------------
    let themes: Vec<&ThemeCtx> = ctx
        .themes
        .iter()
        .filter(|t| t.member_ids.iter().filter(|m| ctx.notes.contains_key(m)).count() >= 1)
        .collect();
    // Any theme of two or more notes can lead an edition (two-note themes are
    // close pairs on a subject of their own; the edition fills out from
    // connections). Smaller themes come up proportionally less often.
    let mut eligible: Vec<&ThemeCtx> = themes.iter().copied().filter(|t| t.member_ids.len() >= 2).collect();
    if eligible.is_empty() {
        eligible = themes.clone();
    }
    if eligible.is_empty() {
        return None;
    }
    let cool_days = (eligible.len() as f64).clamp(2.0, 7.0);
    let scored: Vec<(&ThemeCtx, f64)> = eligible
        .iter()
        .map(|t| {
            let unseen = t.member_ids.iter().filter(|m| last(m).is_none()).count() as f64 / t.member_ids.len().max(1) as f64;
            let s = (W_THEME_RECENCY * recency_decay(t.last_visited, today) + W_THEME_UNSURFACED * unseen)
                * t.feedback_weight
                * (t.member_ids.len() as f64 / npi.max(1) as f64).min(1.0)
                * theme_cooldown(t.last_visited, today, cool_days);
            (*t, s + 1e-6)
        })
        .collect();
    let theme = weighted_pick(&scored, rng)?;
    let members: Vec<&Note> = theme.member_ids.iter().filter_map(|m| ctx.notes.get(m)).filter(|n| n.embedding.is_some()).collect();
    if members.is_empty() {
        return None;
    }
    let tcen = if theme.centroid.is_empty() {
        centroid(&members.iter().filter_map(|n| n.embedding.as_deref()).collect::<Vec<_>>())
    } else {
        theme.centroid.clone()
    };

    let mut reasons: Vec<Reason> = Vec::new();

    // ---- Stage 2: anchor (central AND not shown lately) + fresh ----------
    let anchor_pool: Vec<(&Note, f64)> = members
        .iter()
        .map(|n| {
            let central = (cosine(n.embedding.as_deref().unwrap(), &tcen) as f64).max(0.0);
            let f = freshness(last(&n.id), today);
            (*n, (0.25 + central).powi(2) * (0.05 + f).powi(2))
        })
        .collect();
    let anchor = weighted_pick(&anchor_pool, rng)?;
    reasons.push(Reason {
        title: anchor.title.clone(),
        role: "anchor".into(),
        why: format!("Close to the heart of “{}”, {}.", theme.label, shown_phrase(last(&anchor.id), today)),
    });

    let mut chosen: HashSet<Uuid> = [anchor.id].into();
    let anchor_emb = anchor.embedding.as_deref().unwrap();
    let mut pool: Vec<(&Note, f64)> = members
        .iter()
        .filter(|n| n.id != anchor.id)
        .map(|n| {
            let l = last(&n.id);
            let s = W_FRESH_NEW * if l.is_none() { 1.0 } else { 0.0 }
                + W_FRESH_REL * cosine(n.embedding.as_deref().unwrap(), anchor_emb) as f64
                + W_FRESH_STALE * staleness(l, today);
            (*n, (s.max(0.0) + 1e-6) * (0.1 + freshness(l, today)))
        })
        .collect();
    let mut fresh: Vec<&Note> = Vec::new();
    for _ in 0..(npi - 1).min(4) {
        let Some(p) = weighted_pick(&pool, rng) else { break };
        pool.retain(|(n, _)| n.id != p.id);
        chosen.insert(p.id);
        reasons.push(Reason {
            title: p.title.clone(),
            role: "fresh".into(),
            why: format!("Also in “{}”, {}.", theme.label, shown_phrase(last(&p.id), today)),
        });
        fresh.push(p);
    }

    // ---- Stage 3: connections across the vault ---------------------------
    let mut link_index: HashMap<(Uuid, Uuid), &LinkRow> = HashMap::new();
    for l in &ctx.links {
        link_index.insert((l.src, l.dst), l);
        link_index.insert((l.dst, l.src), l);
    }
    let mut best: HashMap<Uuid, (f64, PickedConnection, f32)> = HashMap::new();
    for base in std::iter::once(anchor).chain(fresh.iter().copied()) {
        let be = base.embedding.as_deref().unwrap();
        for cand in ctx.notes.values() {
            if chosen.contains(&cand.id) || cand.id == base.id || ctx.blocked_pairs.contains(&ordered(base.id, cand.id)) {
                continue;
            }
            let Some(ce) = cand.embedding.as_deref() else { continue };
            let sim = cosine(be, ce);
            let (penalty, flavor) = match link_index.get(&(base.id, cand.id)) {
                Some(l) => match link_penalty(l, cand.updated_at, today) {
                    Some(p) => p,
                    None => continue, // linked and recently touched: you know this one
                },
                None => (0.0, "discovery"),
            };
            let recency = CONNECTION_RECENCY_PENALTY * (1.0 - freshness(last(&cand.id), today));
            let score = sim as f64 - penalty - recency;
            if best.get(&cand.id).is_none_or(|(s, _, _)| score > *s) {
                best.insert(
                    cand.id,
                    (
                        score,
                        PickedConnection {
                            note: picked(cand),
                            base: base.id,
                            flavor,
                            why: format!("shared idea between {} and {}", base.title, cand.title),
                        },
                        sim,
                    ),
                );
            }
        }
    }
    let mut ranked: Vec<(f64, PickedConnection, f32)> = best.into_values().collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let connections: Vec<PickedConnection> = ranked.iter().take(npi.max(2)).map(|(_, c, _)| c.clone()).collect();
    for (_, c, _) in ranked.iter().take(npi.max(2)) {
        chosen.insert(c.note.id);
        let base_title = ctx.notes.get(&c.base).map(|n| n.title.as_str()).unwrap_or("");
        let why = if c.flavor == "reminder" {
            let when = link_index
                .get(&(c.base, c.note.id))
                .and_then(|l| l.created_at)
                .map(|d| format!(" in {}", d.format("%B %Y")))
                .unwrap_or_default();
            format!("You linked this to “{base_title}”{when}; worth revisiting.")
        } else {
            // Raw cosine reads as weak ("36% similar") even for close notes;
            // embedding models rarely score related text much higher.
            format!("Never linked to “{base_title}”, but it’s among the notes closest to it in meaning.")
        };
        reasons.push(Reason { title: c.note.title.clone(), role: "connection".into(), why });
    }

    // ---- Stage 4: wildcard (far from today's theme, not shown lately) ----
    let theme_of: HashMap<Uuid, &ThemeCtx> =
        ctx.themes.iter().flat_map(|t| t.member_ids.iter().map(move |m| (*m, t))).collect();
    let mut far: Vec<(&Note, f32)> = ctx
        .notes
        .values()
        .filter(|n| !chosen.contains(&n.id) && theme_of.get(&n.id).is_none_or(|t| t.id != theme.id))
        .filter_map(|n| emb(&n.id).map(|e| (n, cosine(e, &tcen))))
        .collect();
    far.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.vault_path.cmp(&b.0.vault_path)));
    let take = (far.len() / 4).max(3).min(far.len());
    let wpool: Vec<(&Note, f64)> = far[..take].iter().map(|(n, _)| (*n, (0.05 + freshness(last(&n.id), today)).powi(2))).collect();
    let wildcard = weighted_pick(&wpool, rng);
    let wildcard_from = wildcard.and_then(|w| theme_of.get(&w.id).map(|t| t.label.clone()));
    if let Some(w) = wildcard {
        chosen.insert(w.id);
        let from = wildcard_from.as_deref().map(|l| format!("From “{l}”, ")).unwrap_or_else(|| "A loose note, ".into());
        reasons.push(Reason {
            title: w.title.clone(),
            role: "wildcard".into(),
            why: format!("{from}far from today's theme, {}.", shown_phrase(last(&w.id), today)),
        });
    }

    // ---- Stage 5: forgotten (most overdue anywhere) ----------------------
    let mut cands: Vec<(&Note, f64)> =
        ctx.notes.values().filter(|n| !chosen.contains(&n.id)).map(|n| (n, staleness(last(&n.id), today))).collect();
    cands.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = cands.first().map(|c| c.1).unwrap_or(0.0);
    let ties: Vec<(&Note, f64)> = cands.iter().filter(|c| (c.1 - top).abs() < 1e-9).map(|(n, _)| (*n, 1.0)).collect();
    let forgotten = weighted_pick(&ties, rng);
    if let Some(f) = forgotten {
        let why = match last(&f.id) {
            None => "Never in an edition yet.".to_string(),
            Some(d) => format!("Not seen for {} days, the longest of any note.", (today - d).num_days()),
        };
        reasons.push(Reason { title: f.title.clone(), role: "forgotten".into(), why });
    }

    // ---- Stage 6: what to record -----------------------------------------
    let angle = Some(theme.label.clone());
    let mut records = vec![(anchor.id, "anchor".to_string(), angle.clone())];
    records.extend(fresh.iter().map(|f| (f.id, "fresh".to_string(), angle.clone())));
    records.extend(connections.iter().map(|c| (c.note.id, "connection".to_string(), angle.clone())));
    if let Some(w) = wildcard {
        records.push((w.id, "wildcard".into(), wildcard_from.clone()));
    }
    if let Some(f) = forgotten {
        records.push((f.id, "forgotten".into(), None));
    }

    Some(Selection {
        theme_id: theme.id,
        theme_label: theme.label.clone(),
        anchor: picked(anchor),
        fresh: fresh.iter().map(|n| picked(n)).collect(),
        connections,
        wildcard: wildcard.map(picked),
        wildcard_from,
        forgotten: forgotten.map(picked),
        records,
        reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn note(i: u128, e: Vec<f32>) -> Note {
        Note {
            id: Uuid::from_u128(i),
            vault_path: format!("/v/{i}.md"),
            title: format!("N{i}"),
            content_hash: String::new(),
            substantive: true,
            summary: Some(format!("s{i}")),
            tags: vec![],
            embedding: Some(e),
            updated_at: None,
        }
    }

    /// Two themes of 6; note 1 sits exactly at theme A's centre (the old
    /// engine's anchor every single time).
    fn ctx() -> Context {
        let mut notes = HashMap::new();
        let a: Vec<f32> = vec![1.0, 0.0, 0.0];
        for i in 1..=6u128 {
            let e = if i == 1 { a.clone() } else { vec![1.0, 0.1 * i as f32, 0.05 * (i % 3) as f32] };
            notes.insert(Uuid::from_u128(i), note(i, e));
        }
        for i in 7..=12u128 {
            notes.insert(Uuid::from_u128(i), note(i, vec![0.0, 0.1 * (i - 6) as f32, 1.0]));
        }
        let t = |id: u128, label: &str, r: std::ops::RangeInclusive<u128>, c: Vec<f32>| ThemeCtx {
            id: Uuid::from_u128(1000 + id),
            label: label.into(),
            centroid: c,
            last_visited: None,
            member_ids: r.map(Uuid::from_u128).collect(),
            feedback_weight: 1.0,
        };
        Context {
            themes: vec![t(1, "A", 1..=6, a), t(2, "B", 7..=12, vec![0.0, 0.2, 1.0])],
            notes,
            last_shown: HashMap::new(),
            links: vec![],
            notes_per_issue: 3,
            blocked_pairs: HashSet::new(),
        }
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn selection_is_complete_and_distinct() {
        let c = ctx();
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let s = select(&c, day(11), &mut rng).unwrap();
        assert_eq!(s.fresh.len(), 2);
        assert!(s.connections.len() >= 2);
        let ids: Vec<Uuid> = s.records.iter().map(|r| r.0).collect();
        let uniq: HashSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), uniq.len(), "no note appears twice");
        assert!(s.wildcard.is_some() && s.forgotten.is_some());
        assert_eq!(s.reasons.len(), s.records.len(), "every pick has a reason");
    }

    #[test]
    fn a_two_note_theme_still_makes_an_edition() {
        let mut c = ctx();
        for i in 13..=14u128 {
            c.notes.insert(Uuid::from_u128(i), note(i, vec![0.7, 0.7, 0.1 * (i - 12) as f32]));
        }
        let recent = day(10).and_hms_opt(7, 0, 0).map(|d| d.and_utc());
        for t in &mut c.themes {
            t.last_visited = recent;
        }
        c.themes.push(ThemeCtx {
            id: Uuid::from_u128(1003),
            label: "Pair".into(),
            centroid: vec![0.7, 0.7, 0.15],
            last_visited: None,
            member_ids: vec![Uuid::from_u128(13), Uuid::from_u128(14)],
            feedback_weight: 1.0,
        });
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        let s = select(&c, day(11), &mut rng).unwrap();
        assert_eq!(s.theme_label, "Pair", "the never-visited pair theme comes up");
        assert!([13u128, 14].map(Uuid::from_u128).contains(&s.anchor.id));
        assert_eq!(s.fresh.len(), 1, "the other note of the pair");
        assert!(!s.connections.is_empty(), "the rest comes from connections");
        assert_eq!(s.reasons.len(), s.records.len());
    }

    #[test]
    fn anchor_rotates_over_a_month() {
        // Simulate 30 daily editions feeding seen-history back in: the central
        // note must not dominate, and themes must alternate.
        let mut c = ctx();
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        let mut anchors: HashMap<Uuid, usize> = HashMap::new();
        let mut theme_runs = 0;
        let mut prev_theme = None;
        for d in 1..=30 {
            let today = day(d);
            let s = select(&c, today, &mut rng).unwrap();
            *anchors.entry(s.anchor.id).or_default() += 1;
            if prev_theme == Some(s.theme_id) {
                theme_runs += 1;
            }
            prev_theme = Some(s.theme_id);
            for (id, _, _) in &s.records {
                c.last_shown.insert(*id, today);
            }
            for t in c.themes.iter_mut() {
                if t.id == s.theme_id {
                    t.last_visited = Some(today.and_hms_opt(1, 30, 0).unwrap().and_utc());
                }
            }
        }
        let max = *anchors.values().max().unwrap();
        assert!(max <= 8, "one note anchored {max} of 30 editions: {anchors:?}");
        assert!(anchors.len() >= 6, "only {} distinct anchors", anchors.len());
        assert!(theme_runs <= 3, "same theme on consecutive days {theme_runs} times");
    }

    #[test]
    fn blocked_pairs_and_recent_links_are_skipped() {
        let mut c = ctx();
        // Block every pair with note 7 and check it never shows as a connection.
        for i in 1..=12u128 {
            if i != 7 {
                c.blocked_pairs.insert(ordered(Uuid::from_u128(i), Uuid::from_u128(7)));
            }
        }
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        for _ in 0..20 {
            let s = select(&c, day(11), &mut rng).unwrap();
            assert!(s.connections.iter().all(|x| x.note.id != Uuid::from_u128(7)));
        }
    }

    #[test]
    fn link_penalty_rules() {
        let today = day(11);
        let ts = |y, m, d| Some(NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc());
        let l = |c, s| LinkRow { src: Uuid::nil(), dst: Uuid::nil(), created_at: c, last_seen_at: s };
        assert!(link_penalty(&l(ts(2026, 12, 1), ts(2026, 12, 1)), None, today).is_none(), "recent → excluded");
        let (p, f) = link_penalty(&l(ts(2025, 1, 1), ts(2025, 1, 1)), None, today).unwrap();
        assert_eq!(f, "reminder");
        assert!((0.05..0.5).contains(&p));
    }
}
