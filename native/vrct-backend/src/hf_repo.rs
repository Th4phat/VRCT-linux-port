//! A Hugging Face repo's files at one commit as a catalog lists them (path, size, SHA-256). Shared
//! by the backend's "add a model" (hf_models.rs) and `cargo xtask model-catalog-files`, which
//! includes this file by path: only anyhow and sha2 here (each side reads the JSON with its own
//! library: the xtask has serde but no serde_json, the backend serde_json but no serde).
use anyhow::{bail, Result};
use sha2::{Digest, Sha256};

/// The GETs this needs, each a failure unless it answers 200
pub trait Hub {
    /// The tree listing at `url` (a JSON list of {type, path, size, lfs: {oid}})
    fn tree(&self, url: &str) -> Result<Vec<TreeEntry>>;
    fn bytes(&self, url: &str) -> Result<Vec<u8>>;
}

pub struct TreeEntry {
    /// "file" or "directory"
    pub kind: String,
    pub path: String,
    pub size: u64,
    /// an LFS file's SHA-256
    pub lfs_oid: Option<String>,
}

pub struct RepoFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// The model info at `revision` (a branch, tag or commit): its `sha` is the commit
pub fn info_url(hf: &str, repo: &str, revision: &str) -> String {
    format!("{hf}/api/models/{repo}/revision/{revision}")
}

/// The commit `sha` the info at `revision` gave, checked
pub fn commit(repo: &str, revision: &str, sha: &str) -> Result<String> {
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        bail!("{repo}@{revision}: unexpected commit {sha}");
    }
    Ok(sha.to_string())
}

/// The repo's files (not its folders) at `commit`
/// ponytail: the tree's first page only (1000 entries), refused beyond it.
pub fn files<H: Hub>(hub: &H, hf: &str, repo: &str, commit: &str) -> Result<Vec<TreeEntry>> {
    let tree = hub.tree(&format!("{hf}/api/models/{repo}/tree/{commit}?recursive=true"))?;
    if tree.len() >= 1000 {
        bail!("{repo}: 1000 entries or more, the tree is paged");
    }
    Ok(tree.into_iter().filter(|e| e.kind == "file").collect())
}

/// A pickle: none is listed (only model.bin of the .bin files, which is CTranslate2's own format)
pub fn pickle(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    ["pt", "pth", "pkl", "pickle", "ckpt"].contains(&ext.as_str()) || (ext == "bin" && path != "model.bin")
}

/// What a catalog lists unless told which: every file but README.md, .gitattributes and pickles
pub fn listed(path: &str) -> bool {
    !matches!(path, "README.md" | ".gitattributes") && !pickle(path)
}

/// `entries` with their SHA-256: a large file's is its LFS oid, a small one is downloaded (its size
/// checked) and hashed. A name that could not go into JSON as it is, is refused.
pub fn hashed<H: Hub>(hub: &H, hf: &str, repo: &str, commit: &str, entries: &[&TreeEntry]) -> Result<Vec<RepoFile>> {
    let mut files = vec![];
    for e in entries {
        if !e.path.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\') {
            bail!("{repo}: unexpected file name {:?}", e.path);
        }
        let sha256 = match &e.lfs_oid {
            Some(oid) => oid.clone(),
            None => {
                let body = hub.bytes(&format!("{hf}/{repo}/resolve/{commit}/{}", e.path))?;
                if body.len() as u64 != e.size {
                    bail!("{repo}/{}: {} bytes, the tree says {}", e.path, body.len(), e.size);
                }
                format!("{:x}", Sha256::digest(&body))
            }
        };
        files.push(RepoFile { path: e.path.clone(), size: e.size, sha256 });
    }
    Ok(files)
}
