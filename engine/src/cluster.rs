//! Similarity and themes.
//!
//! Themes come from size-capped average-linkage clustering: start with every
//! note as its own group and keep merging the two most similar groups until
//! there are about N/7 groups, never letting one grow past ~1.8× the average
//! size. Notes in the same folder count as slightly more similar. Groups too
//! small to carry an edition become "loose notes" (still eligible as
//! wildcards and forgotten picks). This replaces UMAP + HDBSCAN, which put 54
//! of 71 notes in one theme.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Bump when the grouping rules change: an engine whose themes were built
/// with older rules rebuilds them once on start (2 = close pairs, 0.3.3).
pub const RULES_VERSION: &str = "2";

/// Notes per theme the clustering aims for in a vault of up to
/// `SMALL_VAULT` notes. Bigger vaults get broader themes: see `theme_size`.
pub const TARGET_THEME_SIZE: f64 = 7.0;
const SMALL_VAULT: f64 = 100.0;
/// How much broader themes get each time the vault grows fivefold.
const GROWTH_PER_5X: f64 = 8.0;
/// No theme may grow past this multiple of the target size.
pub const CAP_FACTOR: f64 = 1.8;
/// Two notes left out of every theme still become a theme of their own when
/// they are at least this similar: a pair on one subject (Indian and US
/// politics) deserves editions even though a theme normally needs more notes.
pub const PAIR_THEME_MIN: f32 = 0.40;
/// Extra similarity for two notes in the same folder.
pub const SAME_FOLDER_BONUS: f32 = 0.04;

/// Target notes per theme for a vault of `n` notes: 7 up to 100 notes, then
/// growing gently (about 15 at 500, 20 at 1,500, 22 at 2,000), so a big vault
/// gets broader themes instead of hundreds of tiny ones.
pub fn theme_size(n: usize) -> f64 {
    let n = n as f64;
    if n <= SMALL_VAULT {
        TARGET_THEME_SIZE
    } else {
        TARGET_THEME_SIZE + GROWTH_PER_5X * (n / SMALL_VAULT).ln() / 5f64.ln()
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn norm(a: &[f32]) -> f32 {
    dot(a, a).sqrt()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (na, nb) = (norm(a), norm(b));
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot(a, b) / (na * nb)
    }
}

pub fn normalized(a: &[f32]) -> Vec<f32> {
    let n = norm(a);
    if n == 0.0 {
        a.to_vec()
    } else {
        a.iter().map(|x| x / n).collect()
    }
}

pub fn centroid(vs: &[&[f32]]) -> Vec<f32> {
    let Some(first) = vs.first() else { return vec![] };
    let mut c = vec![0.0f32; first.len()];
    for v in vs {
        for (ci, x) in c.iter_mut().zip(v.iter()) {
            *ci += x;
        }
    }
    let n = vs.len() as f32;
    c.iter_mut().for_each(|x| *x /= n);
    c
}

/// Same hash as the Python engine, so theme feedback keyed by membership
/// survives the switch: sha256 of the sorted member ids joined by commas.
pub fn membership_hash(ids: &[Uuid]) -> String {
    let mut s: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
    s.sort();
    hex::encode(Sha256::digest(s.join(",").as_bytes()))
}

/// A note as clustering sees it.
pub struct Item<'a> {
    pub id: Uuid,
    pub folder: String,
    pub embedding: &'a [f32],
}

pub fn folder_of(path: &str) -> String {
    Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct Group {
    pub member_ids: Vec<Uuid>,
    pub centroid: Vec<f32>,
    pub membership_hash: String,
}

pub struct Clustering {
    pub themes: Vec<Group>,
    /// Notes in groups too small to be a theme.
    pub loose: Vec<Uuid>,
}

/// Pairwise similarity matrix (cosine + same-folder bonus).
fn similarity_matrix(items: &[Item]) -> Vec<Vec<f32>> {
    let unit: Vec<Vec<f32>> = items.iter().map(|i| normalized(i.embedding)).collect();
    let n = items.len();
    let mut s = vec![vec![0.0f32; n]; n];
    for i in 0..n {
        for j in i + 1..n {
            let mut v = dot(&unit[i], &unit[j]);
            if !items[i].folder.is_empty() && items[i].folder == items[j].folder {
                v += SAME_FOLDER_BONUS;
            }
            s[i][j] = v;
            s[j][i] = v;
        }
    }
    s
}

/// Size-capped average-linkage clustering. `min_theme` is the smallest group
/// that still counts as a theme (an edition needs an anchor plus fresh notes).
pub fn cluster(items: &[Item], min_theme: usize) -> Clustering {
    let n = items.len();
    let min_theme = min_theme.max(2);
    if n == 0 {
        return Clustering { themes: vec![], loose: vec![] };
    }
    let finish = |groups: Vec<Vec<usize>>| -> Clustering {
        let mut kept: Vec<Vec<usize>> = Vec::new();
        let mut left: Vec<usize> = Vec::new();
        for g in groups {
            if g.len() >= min_theme {
                kept.push(g);
            } else {
                left.extend(g);
            }
        }
        // Close pairs among the notes left over become two-note themes, most
        // similar first, each note in at most one pair. Only pairs on a
        // subject of their own: the two must be more alike than either is to
        // any theme (leftovers of a big topic stay out instead of crumbling
        // it into pairs).
        let centres: Vec<Vec<f32>> = kept
            .iter()
            .map(|g| centroid(&g.iter().map(|&i| items[i].embedding).collect::<Vec<_>>()))
            .collect();
        let nearest_theme = |i: usize| centres.iter().map(|c| cosine(items[i].embedding, c)).fold(f32::MIN, f32::max);
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (x, &a) in left.iter().enumerate() {
            for &b in &left[x + 1..] {
                let s = cosine(items[a].embedding, items[b].embedding);
                if s >= PAIR_THEME_MIN && s > nearest_theme(a) && s > nearest_theme(b) {
                    pairs.push((s, a, b));
                }
            }
        }
        pairs.sort_by(|p, q| q.0.total_cmp(&p.0));
        let mut paired: HashSet<usize> = HashSet::new();
        for (_, a, b) in pairs {
            if !paired.contains(&a) && !paired.contains(&b) {
                paired.insert(a);
                paired.insert(b);
                kept.push(vec![a, b]);
            }
        }
        let mut themes = Vec::new();
        for g in kept {
            let ids: Vec<Uuid> = g.iter().map(|&i| items[i].id).collect();
            let vs: Vec<&[f32]> = g.iter().map(|&i| items[i].embedding).collect();
            themes.push(Group { membership_hash: membership_hash(&ids), centroid: centroid(&vs), member_ids: ids });
        }
        let loose = left.iter().filter(|i| !paired.contains(i)).map(|&i| items[i].id).collect();
        themes.sort_by_key(|t| std::cmp::Reverse(t.member_ids.len()));
        Clustering { themes, loose }
    };
    // Too few notes to split meaningfully: one theme.
    if n < 2 * min_theme {
        return finish(vec![(0..n).collect()]);
    }
    let base_target = ((n as f64 / theme_size(n)).round() as usize).max(2);
    let cap = ((CAP_FACTOR * n as f64 / base_target as f64).round() as usize).max(min_theme + 1);
    let sim = similarity_matrix(items);
    // Outliers (a lone note on Vedas, a pair of art notes) end up as groups too
    // small to be themes. They shouldn't count toward the target, or real
    // themes get merged to make up the number. So: cluster, count the small
    // groups, and re-run with the target raised by that many.
    let mut target = base_target;
    let mut groups = agglomerate(sim.clone(), target, cap);
    for _ in 0..4 {
        let small = groups.iter().filter(|g| g.len() < min_theme).count();
        let next = (base_target + small).min(n);
        if next == target {
            break;
        }
        target = next;
        groups = agglomerate(sim.clone(), target, cap);
    }
    finish(groups)
}

/// Average linkage (Lance–Williams update) down to `target` groups, never
/// merging past `cap` members.
fn agglomerate(mut sim: Vec<Vec<f32>>, target: usize, cap: usize) -> Vec<Vec<usize>> {
    let n = sim.len();
    let mut members: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let mut alive: Vec<bool> = vec![true; n];
    let mut count = n;
    while count > target {
        let mut best: Option<(f32, usize, usize)> = None;
        for a in 0..n {
            if !alive[a] {
                continue;
            }
            for b in a + 1..n {
                if !alive[b] || members[a].len() + members[b].len() > cap {
                    continue;
                }
                if best.is_none_or(|(s, _, _)| sim[a][b] > s) {
                    best = Some((sim[a][b], a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { break }; // every remaining merge would break the cap
        let (na, nb) = (members[a].len() as f32, members[b].len() as f32);
        for k in 0..n {
            if alive[k] && k != a && k != b {
                let v = (na * sim[a][k] + nb * sim[b][k]) / (na + nb);
                sim[a][k] = v;
                sim[k][a] = v;
            }
        }
        let moved = std::mem::take(&mut members[b]);
        members[a].extend(moved);
        alive[b] = false;
        count -= 1;
    }
    members.into_iter().zip(alive).filter(|(_, a)| *a).map(|(m, _)| m).collect()
}

/// Jaccard overlap of two member sets.
pub fn jaccard(a: &[Uuid], b: &[Uuid]) -> f64 {
    let sa: HashSet<&Uuid> = a.iter().collect();
    let sb: HashSet<&Uuid> = b.iter().collect();
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// For each note, its `k` most similar other notes (cosine), best first.
pub fn nearest_neighbours(items: &[Item], k: usize) -> HashMap<Uuid, Vec<(Uuid, f32)>> {
    let unit: Vec<Vec<f32>> = items.iter().map(|i| normalized(i.embedding)).collect();
    let mut out = HashMap::new();
    for (i, a) in items.iter().enumerate() {
        let mut v: Vec<(Uuid, f32)> = items
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(j, b)| (b.id, dot(&unit[i], &unit[j])))
            .collect();
        v.sort_by(|x, y| y.1.total_cmp(&x.1));
        v.truncate(k);
        out.insert(a.id, v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u128, folder: &str, e: &'static [f32]) -> Item<'static> {
        Item { id: Uuid::from_u128(id), folder: folder.into(), embedding: e }
    }

    #[test]
    fn membership_hash_matches_python() {
        // python: hashlib.sha256(",".join(sorted([str(UUID(int=2)), str(UUID(int=1))])).encode()).hexdigest()
        let h = membership_hash(&[Uuid::from_u128(2), Uuid::from_u128(1)]);
        assert_eq!(h, "3095786201b3c4d5737d255f7d0004d292a4bc40e4c0a20bc829f1e04b5c5f26");
        assert_eq!(h, membership_hash(&[Uuid::from_u128(1), Uuid::from_u128(2)]), "order-independent");
    }

    #[test]
    fn splits_distinct_topics_and_respects_cap() {
        static A: [f32; 3] = [1.0, 0.05, 0.0];
        static B: [f32; 3] = [0.98, 0.1, 0.0];
        static C: [f32; 3] = [0.0, 1.0, 0.05];
        static D: [f32; 3] = [0.05, 0.97, 0.0];
        static E: [f32; 3] = [0.0, 0.0, 1.0];
        static F: [f32; 3] = [0.1, 0.0, 0.99];
        let mut items = vec![];
        let mut id = 0;
        for _ in 0..4 {
            for e in [&A, &B] {
                id += 1;
                items.push(item(id, "x", e));
            }
            for e in [&C, &D] {
                id += 1;
                items.push(item(id, "y", e));
            }
            for e in [&E, &F] {
                id += 1;
                items.push(item(id, "z", e));
            }
        }
        // 24 notes → target 3 themes, cap ≈ 14
        let c = cluster(&items, 3);
        assert_eq!(c.themes.len(), 3, "{:?}", c.themes.iter().map(|t| t.member_ids.len()).collect::<Vec<_>>());
        assert!(c.themes.iter().all(|t| t.member_ids.len() == 8));
        assert!(c.loose.is_empty());
    }

    #[test]
    fn tiny_vault_is_one_theme_and_small_groups_are_loose() {
        static A: [f32; 2] = [1.0, 0.0];
        let items: Vec<Item> = (0..4).map(|i| item(i, "", &A)).collect();
        let c = cluster(&items, 3);
        assert_eq!(c.themes.len(), 1);
        assert_eq!(c.themes[0].member_ids.len(), 4);
    }

    #[test]
    fn jaccard_and_neighbours() {
        let a = [Uuid::from_u128(1), Uuid::from_u128(2)];
        let b = [Uuid::from_u128(2), Uuid::from_u128(3)];
        assert!((jaccard(&a, &b) - 1.0 / 3.0).abs() < 1e-9);
        static X: [f32; 2] = [1.0, 0.0];
        static Y: [f32; 2] = [0.9, 0.1];
        static Z: [f32; 2] = [0.0, 1.0];
        let items = vec![item(1, "", &X), item(2, "", &Y), item(3, "", &Z)];
        let nn = nearest_neighbours(&items, 1);
        assert_eq!(nn[&Uuid::from_u128(1)][0].0, Uuid::from_u128(2));
    }

    #[test]
    fn theme_size_grows_gently_with_the_vault() {
        assert_eq!(theme_size(70), 7.0);
        assert_eq!(theme_size(100), 7.0);
        assert!((theme_size(500) - 15.0).abs() < 0.01);
        assert!((19.0..21.0).contains(&theme_size(1500)));
        assert!(theme_size(2000) < 23.0);
    }

    #[test]
    fn a_big_tight_topic_splits_but_not_into_crumbs() {
        // 500 notes: one tight 60-note topic plus 440 notes spread over 22
        // distinct topics of 20. Themes should be broad (cap ~27), the tight
        // topic split into a few sub-themes, and no theme past the cap.
        let mut items_data: Vec<(Uuid, Vec<f32>)> = Vec::new();
        let dim = 64;
        let mut seed = 7u64;
        let mut rnd = || { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((seed >> 33) as f32 / u32::MAX as f32) - 0.25 };
        let mut topic = |t: usize, spread: f32, count: usize, out: &mut Vec<(Uuid, Vec<f32>)>| {
            for _ in 0..count {
                let v: Vec<f32> = (0..dim).map(|d| if d % 23 == t % 23 { 1.0 } else { 0.0 } + spread * rnd()).collect();
                out.push((Uuid::new_v4(), normalized(&v)));
            }
        };
        topic(0, 0.05, 60, &mut items_data);
        for t in 1..23 { topic(t, 0.3, 20, &mut items_data); }
        let items: Vec<Item> = items_data.iter().map(|(id, e)| Item { id: *id, folder: String::new(), embedding: e }).collect();
        let c = cluster(&items, 3);
        let cap = (CAP_FACTOR * theme_size(500)).round() as usize + 1;
        assert!(c.themes.iter().all(|t| t.member_ids.len() <= cap), "a theme went past the cap");
        assert!((20..=45).contains(&c.themes.len()), "{} themes for 500 notes", c.themes.len());
        let tight: HashSet<Uuid> = items_data[..60].iter().map(|x| x.0).collect();
        let holding: Vec<usize> = c.themes.iter().map(|t| t.member_ids.iter().filter(|m| tight.contains(m)).count()).filter(|&k| k > 0).collect();
        assert!((2..=4).contains(&holding.len()), "tight topic spread over {holding:?}");
    }

    #[test]
    fn close_leftover_pairs_become_themes_and_one_offs_stay_loose() {
        // Three tight groups of 6, plus a close pair and two unrelated notes.
        let mut data: Vec<(Uuid, Vec<f32>)> = Vec::new();
        for g in 0..3 {
            for k in 0..6 {
                let mut v = vec![0.0f32; 12];
                v[g] = 1.0;
                v[9] = 0.02 * k as f32;
                data.push((Uuid::new_v4(), normalized(&v)));
            }
        }
        let pair = |w: f32| {
            let mut v = vec![0.0f32; 12];
            v[5] = 1.0;
            v[6] = w;
            normalized(&v)
        };
        data.push((Uuid::new_v4(), pair(0.3)));
        data.push((Uuid::new_v4(), pair(0.6)));
        for d in [7, 8] {
            let mut v = vec![0.0f32; 12];
            v[d] = 1.0;
            data.push((Uuid::new_v4(), v));
        }
        let items: Vec<Item> = data.iter().map(|(id, e)| Item { id: *id, folder: String::new(), embedding: e }).collect();
        let c = cluster(&items, 3);
        let pair_ids: HashSet<Uuid> = data[18..20].iter().map(|x| x.0).collect();
        assert!(c.themes.iter().any(|t| t.member_ids.len() == 2 && t.member_ids.iter().all(|m| pair_ids.contains(m))), "the close pair is a theme");
        assert_eq!(c.loose.len(), 2, "the two unrelated notes stay loose");
        assert_eq!(c.themes.len(), 4);
    }
}
