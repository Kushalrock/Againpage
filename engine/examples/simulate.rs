//! Build themes from a vault's data (folder names as labels, no AI calls),
//! then simulate N days of edition picks to check rotation on real data.
//!   cargo run --example simulate -- <export.json | againpage.db> <scratch-dir> [days]
//! An engine database is copied into the scratch dir first; the original is
//! never changed.
use std::collections::HashMap;

use againpage_engine::{cluster, db::ThemeInput, import, open_db, pipeline, selection};
use chrono::{Duration, Utc};
use rand::SeedableRng;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let scratch = std::path::Path::new(&a[2]);
    let db = if a[1].ends_with(".db") {
        std::fs::create_dir_all(scratch)?;
        std::fs::copy(&a[1], scratch.join("againpage.db"))?;
        open_db(scratch)?
    } else {
        let export: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1])?)?;
        let db = open_db(scratch)?;
        import::import(&db, &export)?;
        db
    };
    let days: i64 = a.get(3).and_then(|d| d.parse().ok()).unwrap_or(30);
    let s = db.settings()?;
    let notes = db.active_notes()?;
    let items: Vec<cluster::Item> = notes.iter().filter_map(|n| n.embedding.as_deref().map(|e|
        cluster::Item { id: n.id, folder: cluster::folder_of(&n.vault_path), embedding: e })).collect();
    let c = cluster::cluster(&items, s.notes_per_issue as usize);
    let by_id: HashMap<_, _> = notes.iter().map(|n| (n.id, n)).collect();
    println!("{} notes -> {} themes, {} loose", items.len(), c.themes.len(), c.loose.len());
    let mut inputs = vec![];
    for (i, g) in c.themes.iter().enumerate() {
        let titles: Vec<String> = g.member_ids.iter().map(|m| by_id[m].title.chars().take(38).collect()).collect();
        let label = format!("T{} ({})", i + 1, std::path::Path::new(&by_id[&g.member_ids[0]].vault_path).parent().unwrap().file_name().unwrap().to_string_lossy());
        println!("  {label} [{}]: {}", g.member_ids.len(), titles.join(" | "));
        inputs.push(ThemeInput { label, centroid: g.centroid.clone(), membership_hash: g.membership_hash.clone(), member_ids: g.member_ids.clone(), last_visited_at: None });
    }
    db.replace_themes(&inputs)?;
    let mut ctx = pipeline::selection_context(&db, &s)?;
    let mut rng = rand::rngs::StdRng::seed_from_u64(2026);
    let mut anchors: HashMap<String, usize> = HashMap::new();
    let start = Utc::now().date_naive();
    println!("\nday | theme | anchor  (why)");
    for d in 0..days {
        let today = start + Duration::days(d);
        let sel = selection::select(&ctx, today, &mut rng).unwrap();
        *anchors.entry(sel.anchor.title.clone()).or_default() += 1;
        println!("{:>3} | {} | {}  ({})", d + 1, sel.theme_label, sel.anchor.title.chars().take(45).collect::<String>(), sel.reasons[0].why);
        for (id, _, _) in &sel.records { ctx.last_shown.insert(*id, today); }
        for t in ctx.themes.iter_mut() { if t.id == sel.theme_id { t.last_visited = Some(today.and_hms_opt(12, 0, 0).unwrap().and_utc()); } }
    }
    let mut v: Vec<_> = anchors.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!("\n{} distinct anchors in {days} days; most used: {:?}", v.len(), &v[..3.min(v.len())]);
    Ok(())
}
