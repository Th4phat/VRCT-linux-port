//! Files of a Hugging Face Hub cache (`from_pretrained(repo, cache_dir=...)`), read the way
//! huggingface_hub resolves them offline: `models--{org}--{name}/refs/main` names the snapshot.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// `<cache_dir>/models--org--name/snapshots/<refs/main>/`
pub fn snapshot_dir(cache_dir: &Path, repo_id: &str) -> Result<PathBuf> {
    let repo = cache_dir.join(format!("models--{}", repo_id.replace('/', "--")));
    let refs = repo.join("refs").join("main");
    let commit = std::fs::read_to_string(&refs).with_context(|| format!("{}", refs.display()))?;
    let commit = commit.trim();
    // one folder of snapshots/, never a path out of it (a local model's refs/main is the user's)
    if commit.is_empty() || !commit.bytes().all(|b| b.is_ascii_alphanumeric()) {
        anyhow::bail!("{}: {commit:?} is not a commit", refs.display());
    }
    Ok(repo.join("snapshots").join(commit))
}
