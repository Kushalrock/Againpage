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

/// Notes per theme the clustering aims for.
pub const TARGET_THEME_SIZE: f64 = 7.0;
/// No theme may grow past this multiple of the target size.
pub const CAP_FACTOR: f64 = 1.8;
/// Extra similarity for two notes in the same folder.
pub const SAME_FOLDER_BONUS: f32 = 0.04;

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
        let mut themes = Vec::new();
        let mut loose = Vec::new();
        for g in groups {
            let ids: Vec<Uuid> = g.iter().map(|&i| items[i].id).collect();
            if g.len() >= min_theme {
                let vs: Vec<&[f32]> = g.iter().map(|&i| items[i].embedding).collect();
                themes.push(Group { membership_hash: membership_hash(&ids), centroid: centroid(&vs), member_ids: ids });
            } else {
                loose.extend(ids);
            }
        }
        themes.sort_by_key(|t| std::cmp::Reverse(t.member_ids.len()));
        Clustering { themes, loose }
    };
    // Too few notes to split meaningfully: one theme.
    if n < 2 * min_theme {
        return finish(vec![(0..n).collect()]);
    }
    let base_target = ((n as f64 / TARGET_THEME_SIZE).round() as usize).max(2);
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
}
