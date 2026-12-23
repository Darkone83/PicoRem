//! Read-only profile recovery, independent of power/wallpaper inspection.
use crate::{
    device::{self, Directory},
    layout::{self, Project},
    protocol::{Client, Entry},
    workspace::{Context, Workspace},
    Result,
};

#[derive(Clone, Debug)]
pub struct Record {
    pub entry: Entry,
    pub raw: Option<Vec<u8>>,
    pub project: Option<Project>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Recovery {
    pub directory: Directory,
    pub records: Vec<Record>,
    pub transport: String,
}

fn same_entry(a: &Entry, b: &Entry) -> bool {
    let mut a = a.clone();
    a.active = b.active;
    &a == b
}

/// Read the directory fresh, then download either all profiles or one chosen
/// installed entry. Keep successful records even when another record fails.
pub fn read(c: &mut Client, only: Option<&Entry>) -> Result<Recovery> {
    let info = c.info().map_err(|e| format!("Recovery GET_INFO: {e}"))?;
    if info.caps & (device::MULTI | device::READ_PROFILE) != device::MULTI | device::READ_PROFILE {
        return Err("Remote does not advertise multi-profile readback".into());
    }
    let directory = c
        .directory()
        .map_err(|e| format!("Recovery GET_PROFILE_LIST: {e}"))?;
    if let Some(entry) = only {
        if !directory.entries.iter().any(|e| same_entry(e, entry)) {
            return Err("Selected profile changed on PicoRem; read profiles again".into());
        }
    }
    let mut records = Vec::new();
    for entry in directory
        .entries
        .iter()
        .filter(|e| only.is_none_or(|x| same_entry(e, x)))
    {
        let mut r = Record {
            entry: entry.clone(),
            raw: None,
            project: None,
            error: None,
        };
        match c.read_profile_raw(entry) {
            Ok(bytes) => {
                let decoded = device::verify_image(entry, &bytes)
                    .and_then(|_| {
                        if bytes.starts_with(b"PDP4") {
                            Project::decode(&bytes)
                        } else {
                            layout::recover_legacy(&bytes)
                        }
                    })
                    .and_then(|p| {
                        p.validate_layout()?;
                        Ok(p)
                    });
                match decoded {
                    Ok(p) => r.project = Some(p),
                    Err(e) => r.error = Some(format!("CRC verified, editor cannot decode: {e}")),
                }
                r.raw = Some(bytes);
            }
            Err(e) => r.error = Some(e),
        }
        records.push(r);
    }
    // A local active-profile selection is not a profile modification.
    // Check actual slot/generation/identity/CRC again, as Python does.
    let final_dir = c
        .directory()
        .map_err(|e| format!("Recovery directory recheck: {e}"))?;
    if final_dir.capacity != directory.capacity
        || final_dir.entries.len() != directory.entries.len()
        || !directory
            .entries
            .iter()
            .zip(&final_dir.entries)
            .all(|(a, b)| same_entry(a, b))
    {
        return Err("Installed profiles changed during recovery; read again".into());
    }
    Ok(Recovery {
        directory: final_dir,
        records,
        transport: c.transport_details().to_string(),
    })
}

#[derive(Default, Debug)]
pub struct ImportReport {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub first_id: Option<String>,
}

/// Build a candidate workspace. The caller must save it successfully before
/// replacing the live workspace. Never overwrite a local profile identity.
pub fn import_selected(
    ws: &mut Workspace,
    report: &Recovery,
    chosen: &[bool],
    copies: bool,
) -> Result<ImportReport> {
    if chosen.len() != report.records.len() {
        return Err("Recovery selection changed; read again".into());
    }
    let mut result = ImportReport::default();
    let mut pending: Vec<Context> = Vec::new();
    for (record, selected) in report.records.iter().zip(chosen) {
        if !selected {
            continue;
        }
        let Some(mut project) = record.project.clone() else {
            return Err(format!(
                "{} cannot be imported; save its exact image instead",
                record.entry.name
            ));
        };
        let i = layout::base_info(&project.base)?;
        let id = &project.base[i.ext + 4..i.ext + 20];
        let exists = ws.contexts.iter().chain(&pending).any(|context| {
            layout::base_info(&context.project.base)
                .is_ok_and(|i| &context.project.base[i.ext + 4..i.ext + 20] == id)
        });
        if exists && !copies {
            result.skipped.push(record.entry.name.clone());
            continue;
        }
        if exists {
            project.fork_identity()?;
        }
        let description = if exists {
            "Recovered copy (new identity)"
        } else {
            "Recovered from PicoRem"
        };
        let ctx = Context::new(project, description.into());
        if result.first_id.is_none() {
            result.first_id = Some(ctx.id.clone());
        }
        pending.push(ctx);
        result.imported.push(record.entry.name.clone());
    }
    ws.contexts.extend(pending);
    if let Some(id) = &result.first_id {
        ws.selected = Some(id.clone());
    }
    Ok(result)
}
