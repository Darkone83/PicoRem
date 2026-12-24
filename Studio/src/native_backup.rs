//! Lossless, local-only backups of the native workspace and installed local IR
//! records. The source database, external archives and session keys are excluded.
use crate::{catalog::Model, interop::Queue, workspace::Workspace, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
pub const MAX_BACKUP: usize = 280 * 1024 * 1024;
const FILES: [(&str, usize); 3] = [
    ("studio-workspace.json", 128 * 1024 * 1024),
    ("catalog.json", 128 * 1024 * 1024),
    ("ir-staging.json", crate::interop::STAGING_CAPACITY),
];
const PENDING: &str = ".native-restore-pending";
const FORMAT: &str = "PicoRem.Studio.NativeWorkspace";
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub workspace: Workspace,
    pub models: Vec<Model>,
    pub staging: Queue,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    schema: u8,
    payload: Bundle,
    sha256: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Domain {
    All,
    Configurations,
    Ir,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Merge,
    Replace,
}
fn json<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|e| e.to_string())
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
pub fn bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() > max as u64 {
        return Err(format!("{} exceeds limit", path.display()));
    }
    let mut bytes = Vec::new();
    f.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err("File exceeds limit".into());
    }
    Ok(bytes)
}
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
impl Bundle {
    fn domains(&self) -> Result<[Vec<u8>; 3]> {
        let w = json(&self.workspace)?;
        Workspace::decode(&w)?;
        if let Some(bg) = &self.workspace.preview_wallpaper {
            use base64::Engine;
            let pixels = base64::engine::general_purpose::STANDARD
                .decode(bg)
                .map_err(|_| "Invalid local preview wallpaper encoding")?;
            if pixels.len() != 240 * 320 * 2 {
                return Err("Invalid local preview wallpaper size".into());
            }
        }
        if self
            .workspace
            .selected
            .as_ref()
            .is_some_and(|id| !self.workspace.contexts.iter().any(|c| c.id == *id))
        {
            return Err("Selected configuration does not exist".into());
        }
        // Lossless native catalog, including catalog-only records and metadata.
        // Reject malformed structure rather than silently skipping imported data.
        for m in &self.models {
            if m.commands.is_empty()
                || m.commands.len() > 4096
                || m.commands.iter().any(|c| !c.is_object())
            {
                return Err(format!("Invalid local catalog model: {}", m.model));
            }
        }
        let c = json(&serde_json::json!({"models":self.models}))?;
        let q = self.staging.encode()?;
        for ((name, max), bytes) in FILES.iter().zip([&w, &c, &q]) {
            if bytes.len() > *max {
                return Err(format!("{name} exceeds limit"));
            }
        }
        Ok([w, c, q])
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.domains()?;
        let checksum = digest(&json(self)?);
        let bytes = json(&Envelope {
            format: FORMAT.into(),
            schema: 1,
            payload: self.clone(),
            sha256: checksum,
        })?;
        if bytes.len() > MAX_BACKUP {
            return Err("Native bundle exceeds backup limit".into());
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BACKUP {
            return Err("Native bundle exceeds backup limit".into());
        }
        let e: Envelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if e.format != FORMAT || e.schema != 1 {
            return Err("Incorrect native backup schema/type".into());
        }
        if digest(&json(&e.payload)?) != e.sha256 {
            return Err("Native workspace checksum mismatch; nothing restored".into());
        }
        e.payload.domains()?;
        Ok(e.payload)
    }
    /// Merge does not overwrite conflicting existing contexts, learned commands
    /// or staging identities. For a true restore use Replace after explicit approval.
    /// Original legacy IR/settings domains follow their respective restore domain.
    pub fn restore_candidate(&self, incoming: &Self, domain: Domain, mode: Mode) -> Result<Self> {
        incoming.domains()?;
        let mut next = self.clone();
        if domain != Domain::Ir {
            if mode == Mode::Replace {
                let learned = next.workspace.learned.clone();
                let legacy_ir = next.workspace.legacy_ir.clone();
                next.workspace = incoming.workspace.clone();
                next.workspace.learned = learned;
                next.workspace.legacy_ir = legacy_ir;
            } else {
                for c in &incoming.workspace.contexts {
                    if let Some(existing) = next.workspace.contexts.iter().find(|x| x.id == c.id) {
                        if json(existing)? != json(c)? {
                            return Err(format!("Configuration conflict: {}. Merge retained the current workspace; use an explicit replacement backup if intended.",c.project.name));
                        }
                    } else {
                        let incoming_id = identity(&c.project);
                        if incoming_id.is_some()
                            && next
                                .workspace
                                .contexts
                                .iter()
                                .any(|x| identity(&x.project) == incoming_id)
                        {
                            return Err(format!("Remote identity conflict: {}", c.project.name));
                        }
                        next.workspace.contexts.push(c.clone());
                    }
                }
                if next.workspace.selected.is_none() {
                    next.workspace.selected = incoming.workspace.selected.clone();
                }
                if next.workspace.preview_wallpaper.is_none() {
                    next.workspace.preview_wallpaper = incoming.workspace.preview_wallpaper.clone();
                }
                if next.workspace.legacy_settings.is_none() {
                    next.workspace.legacy_settings = incoming.workspace.legacy_settings.clone();
                }
            }
        }
        if domain != Domain::Configurations {
            if mode == Mode::Replace {
                next.models = incoming.models.clone();
                next.staging = incoming.staging.clone();
                next.workspace.learned = incoming.workspace.learned.clone();
                next.workspace.legacy_ir = incoming.workspace.legacy_ir.clone();
            } else {
                // Exact duplicate records are idempotent. A reused source ID
                // or the same source/path/signal with different metadata is an
                // explicit conflict rather than silently dropping provenance.
                let mut exact = std::collections::HashSet::new();
                let mut indexed = std::collections::HashMap::new();
                let mut signal = std::collections::HashMap::new();
                let key = |m: &Model| -> Result<String> {
                    Ok(digest(&json(&(
                        m.source.as_str(),
                        m.path.as_str(),
                        m.brand.as_str(),
                        m.model.as_str(),
                        m.category.as_str(),
                        &m.commands,
                    ))?))
                };
                for m in &next.models {
                    let h = digest(&json(m)?);
                    exact.insert(h.clone());
                    if let Some(id) = m.original["id"].as_str() {
                        indexed.insert((m.source.clone(), id.to_owned()), h.clone());
                    }
                    signal.insert(key(m)?, h);
                }
                for m in &incoming.models {
                    let h = digest(&json(m)?);
                    if exact.contains(&h) {
                        continue;
                    }
                    let k = key(m)?;
                    let origin = m.original["id"]
                        .as_str()
                        .map(|id| (m.source.clone(), id.to_owned()));
                    if signal.contains_key(&k)
                        || origin.as_ref().is_some_and(|o| indexed.contains_key(o))
                    {
                        return Err(format!("Local catalog conflict: {} {}. Existing record retained; choose replacement if intended.",m.brand,m.model));
                    }
                    if let Some(o) = origin {
                        indexed.insert(o, h.clone());
                    }
                    signal.insert(k, h.clone());
                    exact.insert(h);
                    next.models.push(m.clone());
                }
                next.staging = next.staging.merge(&incoming.staging)?;
                for (id, e) in &incoming.workspace.learned {
                    if let Some(old) = next.workspace.learned.get(id) {
                        if old != e {
                            return Err(format!("Learned command conflict: {id}"));
                        }
                    } else {
                        next.workspace.learned.insert(id.clone(), e.clone());
                    }
                }
                if next.workspace.legacy_ir.is_none() {
                    next.workspace.legacy_ir = incoming.workspace.legacy_ir.clone();
                }
            }
        }
        next.domains()?;
        Ok(next)
    }
}
fn identity(p: &crate::layout::Project) -> Option<[u8; 16]> {
    let i = crate::layout::base_info(&p.base).ok()?;
    p.base[i.ext + 4..i.ext + 20].try_into().ok()
}
fn archive_pending(dir: &Path) -> Result<PathBuf> {
    let folder = dir.join("recovery");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let dst = folder.join(format!("before-native-restore-{}", uuid::Uuid::new_v4()));
    std::fs::rename(dir.join(PENDING), &dst).map_err(|e| e.to_string())?;
    Ok(dst)
}
/// A pending journal contains the exact previous bytes of each existing state
/// file; a missing file means it did not exist. Rollback is idempotent, including
/// after interrupted startup. The source/index SQLite database is never touched.
pub fn rollback_pending(dir: &Path) -> Result<Option<PathBuf>> {
    let pending = dir.join(PENDING);
    if !pending.exists() {
        return Ok(None);
    }
    if !pending.join("READY").is_file() {
        return Err("Native restore journal is incomplete; move it aside only after inspecting the recovery files".into());
    }
    for (name, max) in FILES {
        let saved = pending.join(name);
        let actual = dir.join(name);
        if saved.exists() {
            write_atomic(&actual, &bounded(&saved, max)?)?;
        } else if actual.exists() {
            std::fs::remove_file(actual).map_err(|e| e.to_string())?;
        }
    }
    archive_pending(dir).map(Some)
}
/// Write all domains with an on-disk rollback journal installed before the
/// first replacement. Retain previous raw bytes as a recovery snapshot.
/// Any failed commit rolls back; on process interruption startup rolls back.
pub fn commit(dir: &Path, next: &Bundle) -> Result<PathBuf> {
    commit_inner(dir, next, None)
}
fn commit_inner(dir: &Path, next: &Bundle, fail_after: Option<usize>) -> Result<PathBuf> {
    let data = next.domains()?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if dir.join(PENDING).exists() {
        return Err(
            "Previous native restore pending; restart to recover before making changes".into(),
        );
    }
    let staged = tempfile::Builder::new()
        .prefix(".native-restore-preflight-")
        .tempdir_in(dir)
        .map_err(|e| e.to_string())?;
    for (name, max) in FILES {
        let p = dir.join(name);
        if p.exists() {
            write_atomic(&staged.path().join(name), &bounded(&p, max)?)?;
        }
    }
    write_atomic(
        &staged.path().join("READY"),
        b"PicoRem restore rollback journal v1\n",
    )?;
    let source = staged.keep();
    if let Err(e) = std::fs::rename(&source, dir.join(PENDING)) {
        return Err(format!(
            "Cannot establish restore journal: {e}; previous configuration untouched"
        ));
    }
    let result = (|| {
        for (n, ((name, _), bytes)) in FILES.iter().zip(data.iter()).enumerate() {
            if fail_after == Some(n) {
                return Err::<PathBuf, String>("Injected commit failure".into());
            }
            write_atomic(&dir.join(name), bytes)?;
        }
        archive_pending(dir)
    })();
    match result{Ok(p)=>Ok(p),Err(e)=>match rollback_pending(dir){Ok(_)=>Err(format!("{e}; prior workspace restored")),Err(r)=>Err(format!("{e}; rollback could not finish: {r}. Journal retained; restart Studio before editing."))}}
}
#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Bundle {
        Bundle {
            workspace: Workspace::default(),
            models: vec![],
            staging: Queue::default(),
        }
    }
    #[test]
    fn failed_commit_rolls_back_every_domain() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let previous = empty();
        commit(dir, &previous).unwrap();
        let before: Vec<_> = FILES
            .iter()
            .map(|(name, _)| std::fs::read(dir.join(name)).unwrap())
            .collect();
        let mut next = empty();
        next.workspace.dark = false;
        assert!(commit_inner(dir, &next, Some(1)).is_err());
        for ((name, _), expected) in FILES.iter().zip(before) {
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), expected);
        }
        assert!(!dir.join(PENDING).exists());
    }
    #[test]
    fn restart_recovers_interrupted_restore() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let p = dir.join(PENDING);
        std::fs::create_dir(&p).unwrap();
        write_atomic(&p.join("READY"), b"ready").unwrap();
        write_atomic(&p.join("studio-workspace.json"), b"original").unwrap();
        write_atomic(&dir.join("studio-workspace.json"), b"changed").unwrap();
        write_atomic(&dir.join("catalog.json"), b"newly created").unwrap();
        assert!(rollback_pending(dir).unwrap().is_some());
        assert_eq!(
            std::fs::read(dir.join("studio-workspace.json")).unwrap(),
            b"original"
        );
        assert!(!dir.join("catalog.json").exists());
        assert!(rollback_pending(dir).unwrap().is_none());
    }
}
