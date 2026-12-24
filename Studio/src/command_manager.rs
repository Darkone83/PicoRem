//! Editing the local PDP3 command table underlying a PDP4 project.
//! All consumers are remapped on a clone before the existing compiler validates it.
//! No I/O or transport dependency.
use crate::{
    catalog, interop,
    layout::{self, BaseInfo, Project, KEYS},
    put16, u16le, Result,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
const NAV: [&str; 5] = ["Up", "Left", "OK", "Right", "Down"];
const GESTURE: [&str; 6] = ["Up", "Down", "Left", "Right", "Tap", "Long press"];
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub kind: u16,
    pub payload: Vec<u8>,
    pub references: Vec<String>,
    pub valid: bool,
}
fn base(p: &Project) -> Result<BaseInfo> {
    let i = layout::base_info(&p.base)?;
    if p.base[3] != b'3' {
        return Err("Promote legacy command base first".into());
    }
    Ok(i)
}
fn payload<'a>(p: &'a Project, i: &BaseInfo, n: usize) -> &'a [u8] {
    let o = i.offsets[n];
    let len = u16le(&p.base, o + 24) as usize;
    &p.base[o + 28..o + 28 + len]
}
pub fn leaf_valid(kind: u16, b: &[u8]) -> bool {
    match kind {
        0 => crate::ir::wire_capabilities(b).is_ok(),
        1 | 2 | 4 | 5 => interop::recover_command("Command", "wire", kind, b).is_ok(),
        _ => false,
    }
}
fn roots(p: &Project, i: &BaseInfo) -> Vec<(usize, String)> {
    let mut r = Vec::new();
    let mut add = |n: usize, label: String| {
        if n < i.names.len() {
            r.push((n, label));
        }
    };
    for (n, k) in KEYS.iter().enumerate() {
        add(p.base[40 + n] as usize, format!("Key {k}"));
    }
    for (n, k) in NAV.iter().enumerate() {
        add(p.base[i.ext + 24 + n] as usize, format!("Navigation {k}"));
    }
    let nt = p.base[i.ext + 21] as usize;
    let start = p.base[i.ext + 22] as usize;
    let o = i.ext + 32;
    for (n, t) in p.base[o..o + nt * 50].chunks_exact(50).enumerate() {
        add(
            t[0] as usize,
            format!("Legacy tile {} · {}", n + 1, crate::text(&t[2..])),
        );
    }
    for (n, s) in p.base[o + nt * 50..].chunks_exact(11).enumerate() {
        add(
            s[0] as usize,
            if n < start {
                format!("Activity start {}", n + 1)
            } else {
                format!("Activity stop {}", n - start + 1)
            },
        );
    }
    for page in &p.pages {
        for w in &page.widgets {
            match w.kind {
                1 => add(w.action as usize, format!("{} / {}", page.name, w.label)),
                10 => {
                    for (d, &n) in GESTURE.iter().zip(w.gesture.iter()) {
                        add(n as usize, format!("{} / {} / {d}", page.name, w.label));
                    }
                }
                _ => {}
            }
        }
    }
    r
}
pub fn commands(p: &Project) -> Result<Vec<Command>> {
    let i = base(p)?;
    let mut result: Vec<_> = i
        .names
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let b = payload(p, &i, n);
            Command {
                name: name.clone(),
                kind: i.routes[n],
                payload: b.to_vec(),
                references: vec![],
                valid: if i.routes[n] == 3 {
                    b.chunks_exact(3)
                        .all(|s| leaf_valid(i.routes[s[0] as usize], payload(p, &i, s[0] as usize)))
                } else {
                    leaf_valid(i.routes[n], b)
                },
            }
        })
        .collect();
    for (n, label) in roots(p, &i) {
        result[n].references.push(label);
    }
    for (n, &kind) in i.routes.iter().enumerate() {
        if kind == 3 {
            for (step, s) in payload(p, &i, n).chunks_exact(3).enumerate() {
                result[s[0] as usize].references.push(format!(
                    "Macro {} / step {}",
                    i.names[n],
                    step + 1
                ));
            }
        }
    }
    Ok(result)
}
fn validate_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 23 || !name.bytes().all(|b| (32..=126).contains(&b)) {
        return Err("Command names must be 1–23 printable ASCII characters".into());
    }
    Ok(name)
}
fn finish(p: &mut Project, next: Project) -> Result<()> {
    next.compile()?;
    *p = next;
    Ok(())
}
pub fn rename(p: &mut Project, n: usize, name: &str) -> Result<()> {
    let i = base(p)?;
    let name = validate_name(name)?;
    let o = *i.offsets.get(n).ok_or("Select a command")?;
    if i.names
        .iter()
        .enumerate()
        .any(|(j, s)| j != n && s.eq_ignore_ascii_case(name))
    {
        return Err("A command with this name already exists".into());
    }
    let mut next = p.clone();
    let mut label = Vec::new();
    layout::fixed(&mut label, name, 24);
    next.base[o..o + 24].copy_from_slice(&label);
    finish(p, next)
}
/// Change only the selected leaf payload; all assignments, macro steps, activity
/// retention tags and labels remain untouched. An explicit user action is required.
pub fn replace_signal(p: &mut Project, n: usize, kind: u16, b: &[u8]) -> Result<()> {
    let i = base(p)?;
    if i.routes.get(n).is_none_or(|r| *r == 3) || !leaf_valid(kind, b) {
        return Err("Replacement must be a valid executable leaf command".into());
    }
    let o = i.offsets[n];
    let len = payload(p, &i, n).len();
    let mut record = Vec::new();
    put16(&mut record, b.len() as u16);
    put16(&mut record, kind);
    record.extend(b);
    let mut next = p.clone();
    next.base.splice(o + 24..o + 28 + len, record);
    finish(p, next)
}
pub fn replace_from(p: &mut Project, n: usize, record: &Value) -> Result<()> {
    let (kind, b) = catalog::encode(record)?;
    replace_signal(p, n, kind, &b)
}
/// Retain every command reachable from physical/navigation/legacy/PDP4/activity
/// roots, including all children of reachable macros.
pub fn unused(p: &Project) -> Result<Vec<usize>> {
    let i = base(p)?;
    let mut keep: BTreeSet<_> = roots(p, &i).into_iter().map(|(n, _)| n).collect();
    let mut children = Vec::new();
    for &n in &keep {
        if i.routes[n] == 3 {
            children.extend(payload(p, &i, n).chunks_exact(3).map(|s| s[0] as usize));
        }
    }
    keep.extend(children);
    Ok((0..i.names.len()).filter(|n| !keep.contains(n)).collect())
}
// Rebuild retained command table in leaf/macro order, remapping all ABI and UI
// index fields. A dangling reference is an error, never a silent unassignment.
fn rebuild(
    p: &mut Project,
    remove: &BTreeSet<usize>,
    redirect: Option<(usize, usize)>,
) -> Result<()> {
    let i = base(p)?;
    let order: Vec<_> = (0..i.names.len())
        .filter(|n| !remove.contains(n) && i.routes[*n] != 3)
        .chain((0..i.names.len()).filter(|n| !remove.contains(n) && i.routes[*n] == 3))
        .collect();
    if order.is_empty() {
        return Err("Retain at least one command in a profile".into());
    }
    let mut map = [None; 256];
    map[255] = Some(255);
    for (new, &old) in order.iter().enumerate() {
        map[old] = Some(new as u8);
    }
    if let Some((old, new)) = redirect {
        map[old] = map[new];
    }
    let remap =
        |n: u8| map[n as usize].ok_or_else(|| format!("A command is still referenced (index {n})"));
    let mut next = p.clone();
    let mut b = p.base[..56].to_vec();
    b[6..8].copy_from_slice(&(order.len() as u16).to_le_bytes());
    for n in &mut b[40..55] {
        *n = remap(*n)?;
    }
    for old in order {
        let o = i.offsets[old];
        let mut raw = payload(p, &i, old).to_vec();
        if i.routes[old] == 3 {
            for step in raw.chunks_exact_mut(3) {
                step[0] = remap(step[0])?;
            }
        }
        b.extend_from_slice(&p.base[o..o + 28]);
        b.extend(raw);
    }
    let mut ext = p.base[i.ext..].to_vec();
    for n in &mut ext[24..29] {
        *n = remap(*n)?;
    }
    let nt = ext[21] as usize;
    for t in ext[32..32 + nt * 50].chunks_exact_mut(50) {
        t[0] = remap(t[0])?;
    }
    for a in ext[32 + nt * 50..].chunks_exact_mut(11) {
        a[0] = remap(a[0])?;
    }
    b.extend(ext);
    for page in &mut next.pages {
        for w in &mut page.widgets {
            if w.kind == 1 {
                let n = u8::try_from(w.action)
                    .map_err(|_| "Unassigned widget; finish the draft before deleting commands")?;
                w.action = remap(n)? as u16;
            } else if w.kind == 10 {
                for g in &mut w.gesture {
                    *g = remap(*g)?;
                }
            }
        }
    }
    next.base = b;
    finish(p, next)
}
pub fn remove(p: &mut Project, n: usize) -> Result<()> {
    let c = commands(p)?;
    let cmd = c.get(n).ok_or("Select a command")?;
    if !cmd.references.is_empty() {
        return Err(format!(
            "{} is still used by {}. Replace or unassign these references before removal.",
            cmd.name,
            cmd.references.join(", ")
        ));
    }
    rebuild(p, &BTreeSet::from([n]), None)
}
pub fn prune(p: &mut Project) -> Result<usize> {
    let n = unused(p)?;
    if n.is_empty() {
        return Ok(0);
    }
    rebuild(p, &n.iter().copied().collect(), None)?;
    Ok(n.len())
}
pub fn redirect_and_remove(p: &mut Project, old: usize, new: usize) -> Result<()> {
    let c = commands(p)?;
    if old == new || c.get(old).is_none() || c.get(new).is_none_or(|x| !x.valid) {
        return Err("Choose a distinct valid replacement command".into());
    }
    if (c[old].kind == 3) != (c[new].kind == 3) {
        return Err("Replace a sequence with a sequence, or a leaf with a leaf".into());
    }
    rebuild(p, &BTreeSet::from([old]), Some((old, new)))
}
/// Conservative automatic repair. Never replace a valid leaf or any explicitly
/// mapped macro. Unique exact signals only; external candidates are opt-in.
pub fn repair(p: &mut Project, external: &[Value]) -> Result<Vec<String>> {
    let mut next = p.clone();
    let mut changes = Vec::new();
    for (label, nav, n) in KEYS
        .iter()
        .enumerate()
        .map(|(n, k)| (*k, false, n))
        .chain(NAV.iter().enumerate().map(|(n, k)| (*k, true, n)))
    {
        let i = base(&next)?;
        let pos = if nav { i.ext + 24 + n } else { 40 + n };
        let current = next.base[pos] as usize;
        if current < i.names.len()
            && (i.routes[current] == 3
                || leaf_valid(i.routes[current], payload(&next, &i, current)))
        {
            continue;
        }
        let mut found: BTreeMap<(u16, Vec<u8>), (String, Option<u8>)> = BTreeMap::new();
        for (idx, name) in i.names.iter().enumerate() {
            let k = i.routes[idx];
            let b = payload(&next, &i, idx);
            if crate::studio_tools::matches_control(label, name) && leaf_valid(k, b) {
                found
                    .entry((k, b.to_vec()))
                    .or_insert((name.clone(), Some(idx as u8)));
            }
        }
        for record in external {
            let name = record["name"].as_str().unwrap_or("");
            if crate::studio_tools::matches_control(label, name) {
                if let Ok((k, b)) = catalog::encode(record) {
                    if leaf_valid(k, &b) {
                        found.entry((k, b)).or_insert((name.into(), None));
                    }
                }
            }
        }
        if found.len() == 1 {
            let ((k, b), (name, idx)) = found.into_iter().next().unwrap();
            // Repair an invalid signal in place when its existing label
            // identifies the same control. This also fixes its touch/macro
            // consumers and avoids leaving an invalid packed record behind.
            if current < i.names.len()
                && crate::studio_tools::matches_control(label, &i.names[current])
            {
                replace_signal(&mut next, current, k, &b)?;
                changes.push(format!("{label} → {name} (signal repaired)"));
                continue;
            }
            let idx = if let Some(n) = idx {
                n
            } else {
                crate::workspace::append_command(&mut next, &name, k, &b)?
            };
            let i = base(&next)?;
            next.base[if nav { i.ext + 24 + n } else { 40 + n }] = idx;
            if current < i.names.len()
                && !leaf_valid(i.routes[current], payload(&next, &i, current))
            {
                let old = commands(&next)?;
                if old[current].references.is_empty() {
                    remove(&mut next, current)?;
                }
            }
            changes.push(format!("{label} → {name}"));
        }
    }
    if !changes.is_empty() {
        finish(p, next)?;
    }
    Ok(changes)
}

/// Select the next unobserved, executable essential IR command, then selected
/// commands, then other available IR commands. Opening this test never transmits.
pub fn next_test(
    records: &[Value],
    checked: &[bool],
    observed: &[Option<String>],
) -> Option<usize> {
    let ready = |n: usize| {
        observed.get(n).is_none_or(|v| v.is_none())
            && catalog::encode(&records[n]).is_ok_and(|(k, _)| k == 0)
    };
    for key in [
        "Power", "Vol+", "Vol-", "Ch+", "Ch-", "Up", "Down", "Left", "Right", "OK", "Back",
        "Input", "Mute", "Play", "Home",
    ] {
        if let Some(n) = (0..records.len()).find(|&n| {
            ready(n)
                && crate::studio_tools::matches_control(
                    key,
                    records[n]["name"].as_str().unwrap_or(""),
                )
        }) {
            return Some(n);
        }
    }
    (0..records.len())
        .find(|&n| ready(n) && checked.get(n) == Some(&true))
        .or_else(|| (0..records.len()).find(|&n| ready(n)))
}
pub fn test_identity(m: &catalog::Model, c: &Value) -> Result<String> {
    use sha2::{Digest, Sha256};
    let (kind, payload) = catalog::encode(c)?;
    let a = serde_json::to_vec(&serde_json::json!([
        m.source, m.path, m.brand, m.model, c["id"], c["name"], kind, payload
    ]))
    .map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(a)))
}
