//! Reading the notes folder: which files count, what each note is called, and
//! which other notes it links to. Behaviour matches the Python engine
//! (vault/scan.py, frontmatter.py, links.py).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Resolve an excluded entry against a vault root (relative entries are
/// relative to the root; `~` is expanded).
fn norm_excludes(root: &Path, excluded: &[String]) -> Vec<PathBuf> {
    excluded
        .iter()
        .map(|e| e.trim())
        .filter(|e| !e.is_empty())
        .map(|e| {
            let p = expand_home(e);
            if p.is_absolute() {
                p
            } else {
                let rel = e.trim_start_matches("./");
                let joined = root.join(rel);
                joined.canonicalize().unwrap_or(joined)
            }
        })
        .collect()
}

fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(p)
}

/// Every `.md` file under `root`, skipping excluded folders/files and hidden
/// folders such as `.obsidian` and `.trash`. Absolute, canonical, sorted.
pub fn scan_vault(root: &str, excluded: &[String]) -> Vec<String> {
    let rootp = expand_home(root);
    let rootp = rootp.canonicalize().unwrap_or(rootp);
    let ex = norm_excludes(&rootp, excluded);
    let is_ex = |p: &Path| ex.iter().any(|e| p == e || p.starts_with(e));
    let mut found = Vec::new();
    let walker = walkdir::WalkDir::new(&rootp).follow_links(true).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        if e.depth() > 0 && e.file_type().is_dir() && name.starts_with('.') {
            return false;
        }
        !is_ex(e.path())
    });
    for entry in walker.flatten() {
        if entry.file_type().is_file() && entry.path().extension().is_some_and(|x| x == "md") {
            let p = entry.path().canonicalize().unwrap_or_else(|_| entry.path().to_path_buf());
            found.push(p.to_string_lossy().into_owned());
        }
    }
    found.sort();
    found
}

/// Several notes folders, deduplicated (nesting/symlinks count a note once).
pub fn scan_vaults(roots: &[String], excluded: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for r in roots.iter().filter(|r| !r.trim().is_empty()) {
        seen.extend(scan_vault(r, excluded));
    }
    seen.into_iter().collect()
}

/// The vault root a note lives under, and its path relative to that root.
pub fn split_root<'a>(roots: &'a [String], path: &str) -> Option<(&'a str, String)> {
    let mut best: Option<(&str, String)> = None;
    for r in roots {
        let rp = expand_home(r);
        let rp = rp.canonicalize().unwrap_or(rp);
        if let Ok(rel) = Path::new(path).strip_prefix(&rp) {
            let rel = rel.to_string_lossy().into_owned();
            if best.as_ref().is_none_or(|(_, b)| rel.len() < b.len()) {
                best = Some((r.as_str(), rel));
            }
        }
    }
    best
}

/// `obsidian://open?vault=<root folder name>&file=<path inside the vault>`.
/// Works on any device where the vault has the same name, which is the case
/// for a synced vault even when the engine runs on a server.
pub fn obsidian_url(roots: &[String], path: &str) -> Option<String> {
    let (root, rel) = split_root(roots, path)?;
    let vault = Path::new(root.trim_end_matches('/')).file_name()?.to_string_lossy().into_owned();
    let file = rel.strip_suffix(".md").unwrap_or(&rel).to_string();
    Some(format!(
        "obsidian://open?vault={}&file={}",
        urlencoding::encode(&vault),
        urlencoding::encode(&file)
    ))
}

static FM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^---[ \t]*\r?\n(.*?)\r?\n---[ \t]*(?:\r?\n|$)(.*)$").unwrap());
static H1: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^#\s+(.+?)\s*$").unwrap());
static MD_WIKILINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[(?:[^\]|]*\|)?([^\]]+)\]\]").unwrap());
static MD_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap());
// Rust's regex has no backreferences, so each emphasis marker gets its own pattern.
static MD_EMPH: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [r"\*\*\*(.+?)\*\*\*", r"\*\*(.+?)\*\*", r"\*(.+?)\*", r"___(.+?)___", r"__(.+?)__", r"\b_(.+?)_\b", r"`(.+?)`"]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
});

/// Strip inline markdown (emphasis, code, links, wikilinks) from a title.
pub fn clean_title(s: &str) -> String {
    let mut s = MD_WIKILINK.replace_all(s.trim(), "$1").into_owned();
    s = MD_LINK.replace_all(&s, "$1").into_owned();
    loop {
        let prev = s.clone();
        for re in MD_EMPH.iter() {
            s = re.replace_all(&s, "$1").into_owned();
        }
        if s == prev {
            break;
        }
    }
    s.trim().to_string()
}

/// Split YAML frontmatter from the body. Bad YAML → empty frontmatter.
pub fn parse_frontmatter(text: &str) -> (serde_yaml::Mapping, String) {
    match FM.captures(text) {
        Some(c) => {
            let fm = serde_yaml::from_str::<serde_yaml::Value>(&c[1])
                .ok()
                .and_then(|v| v.as_mapping().cloned())
                .unwrap_or_default();
            (fm, c[2].to_string())
        }
        None => (serde_yaml::Mapping::new(), text.to_string()),
    }
}

/// Title: frontmatter `title`, else the file name, which is what Obsidian
/// shows and what `[[links]]` use. (The first `# H1` was used before 0.3.2,
/// but notes split into "PART A / PART B" sections got a section heading as
/// their title.) The H1 is only a fallback for a file with no usable name.
pub fn title_for(path: &str, fm: &serde_yaml::Mapping, body: &str) -> String {
    if let Some(t) = fm.get("title").and_then(|v| v.as_str()) {
        let ct = clean_title(t);
        if !ct.is_empty() {
            return ct;
        }
    }
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
    if !stem.is_empty() {
        return stem;
    }
    H1.captures(body).map(|c| clean_title(&c[1])).unwrap_or_default()
}

/// Every heading in a note (any level), cleaned: for finding the note an
/// edition named by one of its section headings.
pub fn headings(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|l| l.trim_start().strip_prefix('#'))
        .map(|l| l.trim_start_matches('#'))
        .filter(|l| l.starts_with(' '))
        .map(|l| clean_title(l.trim()))
        .filter(|l| !l.is_empty())
        .collect()
}

/// A name reduced for matching: lower case, letters and digits only (no
/// punctuation, apostrophe styles or emoji), no leading "the/a/an".
pub fn name_key(s: &str) -> String {
    let words: Vec<String> = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(String::from)
        .collect();
    let skip = usize::from(words.len() > 1 && matches!(words[0].as_str(), "the" | "a" | "an"));
    words[skip..].join(" ")
}

/// The keys a name might match by: the whole name, without a trailing
/// "(…)", and each part when split at " — ", " – ", " - ", ": ", " | " or an arrow.
/// Keys shorter than 3 characters are dropped. Whole name first.
pub fn name_variants(s: &str) -> Vec<String> {
    let strip = |x: &str| -> String {
        let x = x.trim();
        match (x.ends_with(')'), x.rfind('(')) {
            (true, Some(i)) if i > 0 => x[..i].trim().to_string(),
            _ => x.to_string(),
        }
    };
    let mut raw = vec![s.to_string(), strip(s)];
    let mut parts = vec![s.to_string()];
    for sep in [" — ", " – ", " - ", ": ", " | ", " → ", " -> "] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(String::from).collect::<Vec<_>>()).collect();
    }
    if parts.len() > 1 {
        for p in &parts {
            raw.push(p.clone());
            raw.push(strip(p));
        }
    }
    let mut out: Vec<String> = Vec::new();
    for k in raw.iter().map(|r| name_key(r)) {
        if k.chars().count() >= 3 && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// Edit distance, for "Philanthropy" vs "Philanthrophy".
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\]]+?)\]\]").unwrap());
static MDL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^!])\[[^\]]*\]\(([^)]+)\)").unwrap());

/// Link targets in a note body: `[[wikilinks]]` (alias and heading dropped)
/// and relative markdown links to `.md` files. Images and URLs are skipped.
pub fn parse_links(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for c in WIKI.captures_iter(body) {
        let raw = &c[1];
        let t = raw.split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    for c in MDL.captures_iter(body) {
        let t = c[2].trim();
        if ["http://", "https://", "mailto:", "#"].iter().any(|p| t.starts_with(p)) {
            continue;
        }
        if t.ends_with(".md") {
            out.push(t.to_string());
        }
    }
    out
}

/// Map of note stems and full paths → path, for resolving link targets.
pub fn known_map(paths: &[String]) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for p in paths {
        if let Some(stem) = Path::new(p).file_stem() {
            m.insert(stem.to_string_lossy().into_owned(), p.clone());
        }
        m.insert(p.clone(), p.clone());
    }
    m
}

pub fn resolve_link(target: &str, known: &HashMap<String, String>) -> Option<String> {
    if let Some(p) = known.get(target) {
        return Some(p.clone());
    }
    if let Some(no_ext) = target.strip_suffix(".md") {
        if let Some(p) = known.get(no_ext) {
            return Some(p.clone());
        }
    }
    let name = Path::new(target).file_name()?.to_string_lossy().into_owned();
    let stem = name.strip_suffix(".md").unwrap_or(&name);
    known.get(stem).cloned()
}

pub fn content_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_strip_markdown() {
        assert_eq!(clean_title("**The Engineers' Republic**"), "The Engineers' Republic");
        assert_eq!(clean_title("[[target|Shown]] and [x](y)"), "Shown and x");
        assert_eq!(clean_title("`code` _it_ ***b***"), "code it b");
        assert_eq!(clean_title("snake_case_name"), "snake_case_name");
    }

    #[test]
    fn title_precedence() {
        let (fm, body) = parse_frontmatter("---\ntitle: \"*FM*\"\n---\n# H1\nbody");
        assert_eq!(title_for("/v/a.md", &fm, &body), "FM");
        let (fm, body) = parse_frontmatter("# **Head**\ntext");
        assert_eq!(title_for("/v/a.md", &fm, &body), "a", "the file name beats the first heading");
        let (fm, body) = parse_frontmatter("no heading");
        assert_eq!(title_for("/v/My Note.md", &fm, &body), "My Note");
        let (fm, body) = parse_frontmatter("---\n: bad: [yaml\n---\nbody");
        assert!(fm.is_empty());
        assert_eq!(body, "body");
    }

    #[test]
    fn links_parse_and_resolve() {
        let l = parse_links("see [[B|alias]] and [[C#h]] and ![img](x.md) and [d](notes/d.md) [w](https://x.md)");
        assert_eq!(l, vec!["B", "C", "notes/d.md"]);
        let known = known_map(&["/v/B.md".into(), "/v/notes/d.md".into()]);
        assert_eq!(resolve_link("B", &known).as_deref(), Some("/v/B.md"));
        assert_eq!(resolve_link("notes/d.md", &known).as_deref(), Some("/v/notes/d.md"));
        assert_eq!(resolve_link("missing", &known), None);
    }

    #[test]
    fn scan_skips_hidden_and_excluded() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join(".obsidian")).unwrap();
        std::fs::create_dir_all(r.join("Againpage")).unwrap();
        std::fs::create_dir_all(r.join("sub")).unwrap();
        std::fs::write(r.join("a.md"), "a").unwrap();
        std::fs::write(r.join("sub/b.md"), "b").unwrap();
        std::fs::write(r.join(".obsidian/c.md"), "c").unwrap();
        std::fs::write(r.join("Againpage/e.md"), "e").unwrap();
        std::fs::write(r.join("x.txt"), "x").unwrap();
        let root = r.to_string_lossy().into_owned();
        let found = scan_vaults(std::slice::from_ref(&root), &["Againpage".into()]);
        let names: Vec<_> = found.iter().map(|p| Path::new(p).file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["a.md", "b.md"]);
        let url = obsidian_url(&[root], &found[1]).unwrap();
        assert!(url.ends_with("&file=sub%2Fb"), "{url}");
    }
}
