//! Show how a vault's notes group into themes, without AI calls or changes.
//!   cargo run --example themes -- path/to/againpage.db
use againpage_engine::cluster::{self, Item};
use againpage_engine::db::Db;

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("usage: themes <againpage.db>");
    let db = Db::open(std::path::Path::new(&path))?;
    let s = db.settings()?;
    let notes: Vec<_> = db.active_notes()?.into_iter().filter(|n| n.embedding.is_some()).collect();
    let items: Vec<Item> = notes
        .iter()
        .map(|n| Item { id: n.id, folder: cluster::folder_of(&n.vault_path), embedding: n.embedding.as_deref().unwrap() })
        .collect();
    let min_theme = s.notes_per_issue.max(2) as usize;
    let c = cluster::cluster(&items, min_theme);
    let title = |id| notes.iter().find(|n| n.id == id).map(|n| n.title.clone()).unwrap_or_default();
    println!("{} notes → {} themes, {} loose (min theme {min_theme}, target size {:.1})", notes.len(), c.themes.len(), c.loose.len(), cluster::theme_size(notes.len()));
    for (i, t) in c.themes.iter().enumerate() {
        let names: Vec<String> = t.member_ids.iter().map(|&id| title(id)).collect();
        println!("\n[{i}] {} notes: {}", t.member_ids.len(), names.join(" · "));
    }
    println!("\nloose (nearest theme, similarity):");
    for &id in &c.loose {
        let e = notes.iter().find(|n| n.id == id).and_then(|n| n.embedding.as_deref()).unwrap();
        let best = c.themes.iter().enumerate().map(|(i, t)| (i, cluster::cosine(e, &t.centroid))).max_by(|a, b| a.1.total_cmp(&b.1));
        println!("  {} → {:?}", title(id), best.map(|(i, s)| (i, (s * 100.0).round() / 100.0)));
    }
    println!("\nloose × loose similarity (≥ 0.30):");
    for (i, &a) in c.loose.iter().enumerate() {
        for &b in &c.loose[i + 1..] {
            let ea = notes.iter().find(|n| n.id == a).and_then(|n| n.embedding.as_deref()).unwrap();
            let eb = notes.iter().find(|n| n.id == b).and_then(|n| n.embedding.as_deref()).unwrap();
            let sim = cluster::cosine(ea, eb);
            if sim >= 0.30 {
                println!("  {:.2}  {} ~ {}", sim, title(a), title(b));
            }
        }
    }
    println!("\ntheme cohesion (average similarity of members to their theme's centre):");
    for (i, t) in c.themes.iter().enumerate() {
        let sims: Vec<f32> = t.member_ids.iter().filter_map(|&id| notes.iter().find(|n| n.id == id)).map(|n| cluster::cosine(n.embedding.as_deref().unwrap(), &t.centroid)).collect();
        println!("  [{i}] {:.2} (lowest member {:.2})", sims.iter().sum::<f32>() / sims.len() as f32, sims.iter().cloned().fold(1.0, f32::min));
    }
    Ok(())
}
