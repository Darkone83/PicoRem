//! Read-only legacy catalog browsing, with lazy Harmony code-set resolution.
//! A snapshot is stored in the evaluation workspace; the original is never edited.
use crate::{catalog::Model, Result};
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
#[derive(Clone, Debug)]
pub struct Row {
    pub id: String,
    pub brand: String,
    pub model: String,
    pub category: String,
    pub source: String,
}
fn open(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())
}
pub fn snapshot(src: &Path, dest: &Path) -> Result<usize> {
    let db = open(src)?;
    let n: usize = db
        .query_row("SELECT count(*) FROM models", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let dir = dest.parent().ok_or("Missing catalog directory")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("catalog-{}.sqlite3", uuid::Uuid::new_v4()));
    db.execute(
        "VACUUM INTO ?1",
        [tmp.to_str().ok_or("Invalid catalog path")?],
    )
    .map_err(|e| e.to_string())?;
    if dest.exists() {
        let old = dir.join(format!("catalog-previous-{}.sqlite3", uuid::Uuid::new_v4()));
        std::fs::rename(dest, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&tmp, dest) {
            let _ = std::fs::rename(old, dest);
            return Err(e.to_string());
        }
    } else {
        std::fs::rename(tmp, dest).map_err(|e| e.to_string())?;
    }
    Ok(n)
}
/// Verified full SQLite snapshot. Unlike a JSON export, this preserves
/// every indexed row, source revision, validation result and deferred
/// Harmony reference. External archive contents remain separate.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexBackup {
    pub models: usize,
    pub bytes: u64,
    pub deferred: usize,
    pub previous: Option<PathBuf>,
}
fn index_counts(db: &Connection) -> Result<(usize, usize)> {
    if !has_table(db, "models") {
        return Err("Not a PicoRem catalog: models table missing".into());
    }
    // Check the shared native/Python schema without rewriting it.
    db.prepare("SELECT id,source,revision,path,category,brand,model,commands,command_names,license FROM models LIMIT 0")
        .map_err(|e| format!("Incompatible PicoRem catalog schema: {e}"))?;
    let health: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if health != "ok" {
        return Err(format!("Catalog integrity check failed: {health}"));
    }
    let models = db.query_row("SELECT count(*) FROM models", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let deferred = if has_table(db, "harmony_refs") {
        db.prepare("SELECT id,codeset FROM harmony_refs LIMIT 0").map_err(|e| e.to_string())?;
        if !has_table(db, "harmony_mounts") {
            return Err("Deferred Harmony archive metadata is missing".into());
        }
        db.prepare("SELECT source,root FROM harmony_mounts LIMIT 0").map_err(|e| e.to_string())?;
        db.query_row("SELECT count(*) FROM harmony_refs", [], |r| r.get(0)).map_err(|e| e.to_string())?
    } else { 0 };
    Ok((models, deferred))
}
pub fn model_count(path: &Path) -> Result<usize> {
    open(path)?.query_row("SELECT count(*) FROM models", [], |r| r.get(0)).map_err(|e| e.to_string())
}
fn destination_idle(destination: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = destination.as_os_str().to_os_string();
        sidecar.push(suffix);
        if Path::new(&sidecar).exists() {
            return Err("Destination has active SQLite journal files. Close other Studio instances before retrying.".into());
        }
    }
    Ok(())
}
pub fn backup_index(source: &Path, destination: &Path) -> Result<IndexBackup> {
    if !source.is_file() {
        return Err("No indexed catalog file was found".into());
    }
    if std::fs::canonicalize(source).ok() == std::fs::canonicalize(destination).ok() {
        return Err("Choose a different file from the active catalog".into());
    }
    if destination.exists() && !destination.is_file() {
        return Err("The backup destination is not a regular file".into());
    }
    // Never replace a live database with sidecars (another process may
    // own them). Existing Studio workers are also gated by the caller.
    destination_idle(destination)?;
    let db = open(source)?;
    let counts = index_counts(&db)?;
    let dir = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = tempfile::Builder::new().prefix("picorem-index-").tempdir_in(dir).map_err(|e| e.to_string())?;
    let image = tmp.path().join("catalog.sqlite3");
    db.execute("VACUUM INTO ?1", [image.to_str().ok_or("Invalid catalog path")?])
        .map_err(|e| e.to_string())?;
    drop(db);
    let check = open(&image)?;
    let verified = index_counts(&check)?;
    drop(check);
    if counts != verified {
        return Err("Catalog changed during snapshot; retry when indexing is idle".into());
    }
    let bytes = std::fs::metadata(&image).map_err(|e| e.to_string())?.len();
    destination_idle(destination)?;
    let previous = if destination.exists() {
        let file = dir.join(format!("catalog-previous-{}.sqlite3", uuid::Uuid::new_v4()));
        std::fs::rename(destination, &file).map_err(|e| e.to_string())?;
        Some(file)
    } else { None };
    if let Err(e) = std::fs::rename(&image, destination) {
        if let Some(old) = &previous {
            if let Err(rollback) = std::fs::rename(old, destination) {
                return Err(format!("Snapshot install failed: {e}; previous database retained at {} (restore failed: {rollback})", old.display()));
            }
        }
        return Err(format!("Snapshot install failed; original retained: {e}"));
    }
    Ok(IndexBackup { models: verified.0, deferred: verified.1, bytes, previous })
}
fn has_table(db: &Connection, name: &str) -> bool {
    db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
        [name],
        |r| r.get::<_, u32>(0),
    )
    .unwrap_or(0)
        > 0
}
pub fn search(path: &Path, query: &str, offset: usize) -> Result<(usize, Vec<Row>)> {
    search_filtered(path, query, offset, "", "", false)
}
pub fn filters(path: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let db = open(path)?;
    let values = |sql: &str| -> Result<Vec<String>> {
        let mut stmt = db.prepare(sql).map_err(|e| e.to_string())?;
        let out = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    };
    Ok((
        {
            let mut cats:Vec<_>=values("SELECT DISTINCT category FROM models WHERE category IS NOT NULL ORDER BY category COLLATE NOCASE")?.into_iter().map(|c|crate::discovery::category(&c)).collect();
            cats.sort_by_key(|c| c.to_lowercase());
            cats.dedup();
            cats
        },
        values("SELECT DISTINCT source FROM models ORDER BY source COLLATE NOCASE")?,
    ))
}
#[derive(Clone, Debug)]
pub struct SearchPage {
    pub count: usize,
    pub rows: Vec<Row>,
    pub family: Option<String>,
}
#[derive(Clone, Debug)]
pub struct SourceStatus {
    pub source: String,
    pub models: usize,
    pub revision: String,
    pub deferred: usize,
}
pub fn inventory(path: &Path) -> Result<Vec<SourceStatus>> {
    let db = open(path)?;
    let (deferred, join) = if has_table(&db, "harmony_refs") {
        (
            "count(harmony_refs.id)",
            " LEFT JOIN harmony_refs ON models.id=harmony_refs.id",
        )
    } else {
        ("0", "")
    };
    let mut stmt=db.prepare(&format!("SELECT source,count(*),COALESCE(MAX(revision),''),{deferred} FROM models{join} GROUP BY source ORDER BY source")).map_err(|e|e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SourceStatus {
                source: r.get(0)?,
                models: r.get(1)?,
                revision: r.get(2)?,
                deferred: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}
fn like(s: &str) -> String {
    s.to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
fn compact_sql(s: &str) -> String {
    let mut sql = format!("lower({s})");
    for ch in [" ", "-", "_", ".", "/", "*", "(", ")"] {
        sql = format!("replace({sql},'{ch}','')");
    }
    sql
}
pub fn search_filtered(
    path: &Path,
    query: &str,
    offset: usize,
    category: &str,
    source: &str,
    collapse: bool,
) -> Result<(usize, Vec<Row>)> {
    let s = crate::discovery::Search {
        query: query.into(),
        offset,
        category: category.into(),
        source: source.into(),
        collapse,
        ..Default::default()
    };
    let page = discover(path, &s)?;
    Ok((page.count, page.rows))
}
pub fn discover(path: &Path, search: &crate::discovery::Search) -> Result<SearchPage> {
    let mut db = open(path)?;
    // A read transaction makes count and page refer to the same committed catalog.
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut page = ranked(&tx, search)?;
    if page.count == 0 && search.related {
        if let Some((brand, query)) = crate::discovery::family(&search.query, &search.brand) {
            let candidate = crate::discovery::Search {
                brand,
                query: query.clone(),
                related: false,
                ..search.clone()
            };
            page = ranked_family(&tx, &candidate, &search.query)?;
            if page.count > 0 {
                page.family = Some(query)
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(page)
}
fn ranked(db: &Connection, s: &crate::discovery::Search) -> Result<SearchPage> {
    ranked_family(db, s, "")
}
fn ranked_family(
    db: &Connection,
    s: &crate::discovery::Search,
    original: &str,
) -> Result<SearchPage> {
    let has_names = db
        .prepare("SELECT command_names FROM models LIMIT 0")
        .is_ok();
    let hay = if has_names {
        "COALESCE(brand,'') || ' ' || COALESCE(model,'') || ' ' || COALESCE(category,'') || ' ' || COALESCE(source,'') || ' ' || COALESCE(path,'') || ' ' || COALESCE(command_names,'')"
    } else {
        "COALESCE(brand,'') || ' ' || COALESCE(model,'') || ' ' || COALESCE(category,'') || ' ' || COALESCE(source,'') || ' ' || COALESCE(path,'')"
    };
    let mut vals: Vec<String> = vec![];
    let mut clauses = vec![];
    // Apply transport before counting, duplicate grouping, pagination and
    // related-model fallback. Keep legacy/default queries byte-compatible.
    use crate::discovery::Transport;
    let hid = "(lower(coalesce(source,'')) IN (?,?) OR lower(coalesce(category,''))='ble hid')";
    let mqtt = "(lower(coalesce(source,'')) IN (?,?) OR lower(coalesce(category,''))='mqtt')";
    let selected = match s.transport {
        Transport::Any => vec![],
        Transport::Infrared => vec![(format!("NOT {hid}"), crate::ble_hid::SOURCE), (format!("NOT {mqtt}"),crate::mqtt::SOURCE)],
        Transport::Bluetooth => vec![(hid.into(),crate::ble_hid::SOURCE)],
        Transport::Mqtt => vec![(mqtt.into(),crate::mqtt::SOURCE)],
    };
    for (pred, source) in selected {
        clauses.push(pred);
        vals.push(source.into()); vals.push(format!("local-studio:{source}"));
    }
    if !s.category.is_empty() {
        let mut stmt = db
            .prepare("SELECT DISTINCT category FROM models WHERE category IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let cats = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let equivalent: Vec<_> = cats
            .into_iter()
            .filter(|c| {
                crate::discovery::category(c)
                    .eq_ignore_ascii_case(&crate::discovery::category(&s.category))
            })
            .collect();
        if equivalent.is_empty() {
            return Ok(SearchPage {
                count: 0,
                rows: vec![],
                family: None,
            });
        }
        clauses.push(format!(
            "category IN ({})",
            vec!["?"; equivalent.len()].join(",")
        ));
        vals.extend(equivalent);
    }
    if !s.brand.trim().is_empty() {
        clauses.push("lower(brand) LIKE ? ESCAPE '\\'".into());
        vals.push(format!("%{}%", like(s.brand.trim())));
    }
    if !s.source.is_empty() {
        clauses.push("source=?".into());
        vals.push(s.source.clone());
    }
    let compact = compact_sql("COALESCE(model,'') || ' ' || COALESCE(path,'')");
    for term in s.query.split_whitespace().take(12) {
        if term.len() == 1 && term.as_bytes()[0].is_ascii_alphanumeric() {
            let mut word_hay = format!("lower({hay})");
            for ch in ["-", "_", ".", "/", "(", ")", ":", ",", "*"] {
                word_hay = format!("replace({word_hay},'{ch}',' ')");
            }
            clauses.push(format!("(' '||{word_hay}||' ') LIKE ?"));
            vals.push(format!("% {} %", term.to_ascii_lowercase()));
            continue;
        }
        vals.push(format!("%{}%", like(term)));
        let norm = crate::discovery::normalized(term);
        if norm.len() >= 4 && norm.bytes().any(|c| c.is_ascii_digit()) {
            clauses.push(format!(
                "(lower({hay}) LIKE ? ESCAPE '\\' OR {compact} LIKE ?)"
            ));
            vals.push(format!("%{norm}%"));
        } else {
            clauses.push(format!("lower({hay}) LIKE ? ESCAPE '\\'"));
        }
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    // Collapse within the filtered result, not across nonmatching sources.
    let from = if s.collapse && has_table(db, "duplicate_index") {
        format!(" FROM models WHERE id IN (SELECT MIN(models.id) FROM models LEFT JOIN duplicate_index ON models.id=duplicate_index.id{where_sql} GROUP BY CASE WHEN duplicate_index.identity IS NULL THEN 'id:'||models.id ELSE 'group:'||duplicate_index.identity END)")
    } else {
        format!(" FROM models{where_sql}")
    };
    let count = db
        .query_row(
            &format!("SELECT count(*){from}"),
            rusqlite::params_from_iter(vals.iter()),
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let q = s.query.trim();
    let mut rank = if q.is_empty() {
        String::new()
    } else {
        let n = crate::discovery::normalized(q);
        vals.extend([
            q.to_lowercase(),
            q.to_lowercase(),
            n.clone(),
            n,
            q.to_lowercase(),
            format!("{}%", like(q)),
        ]);
        format!("CASE WHEN lower(model)=? OR lower(brand||' '||model)=? OR {}=? OR {}=? THEN 0 WHEN lower(brand)=? THEN 1 WHEN lower(model) LIKE ? ESCAPE '\\' THEN 2 ELSE 3 END,",compact_sql("model"),compact_sql("brand||model"))
    };
    if !original.is_empty() && s.brand.eq_ignore_ascii_case("Apple") && s.query == "Apple TV" {
        rank=format!("CASE WHEN {} LIKE '%4thgeneration%' OR {} LIKE '%tvhd%' OR {} LIKE '%a1625%' THEN 0 ELSE 1 END,{rank}",compact_sql("model"),compact_sql("model"),compact_sql("model"));
    }
    let mut stmt=db.prepare(&format!("SELECT id,COALESCE(brand,''),COALESCE(model,''),COALESCE(category,''),COALESCE(source,''){from} ORDER BY {rank} brand COLLATE NOCASE,model COLLATE NOCASE,id LIMIT {} OFFSET {}",crate::discovery::PAGE,s.offset)).map_err(|e|e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(vals.iter()), |r| {
            Ok(Row {
                id: r.get(0)?,
                brand: r.get(1)?,
                model: r.get(2)?,
                category: r.get(3)?,
                source: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(SearchPage {
        count,
        rows,
        family: None,
    })
}
pub fn alternatives(path: &Path, id: &str) -> Result<Vec<Row>> {
    let db = open(path)?;
    if !has_table(&db, "duplicate_index") {
        return Ok(vec![]);
    }
    let mut stmt=db.prepare("SELECT models.id,brand,model,category,source FROM models JOIN duplicate_index ON models.id=duplicate_index.id WHERE identity=(SELECT identity FROM duplicate_index WHERE id=?1) AND models.id<>?1 ORDER BY source,path LIMIT 200").map_err(|e|e.to_string())?;
    let result = stmt
        .query_map([id], |r| {
            Ok(Row {
                id: r.get(0)?,
                brand: r.get(1)?,
                model: r.get(2)?,
                category: r.get(3)?,
                source: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(result)
}
pub fn diagnostics(path: &Path) -> Result<Value> {
    let db = open(path)?;
    let mut q=db.prepare("SELECT source,count(*),count(DISTINCT brand),count(DISTINCT category) FROM models GROUP BY source ORDER BY source").map_err(|e|e.to_string())?;
    let sources=q.query_map([],|r|Ok(json!({"source":r.get::<_,String>(0)?,"models":r.get::<_,u64>(1)?,"brands":r.get::<_,u64>(2)?,"categories":r.get::<_,u64>(3)?}))).map_err(|e|e.to_string())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    let count = |table: &str| -> u64 {
        if has_table(&db, table) {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or(0)
        } else {
            0
        }
    };
    Ok(
        json!({"sources":sources,"deferred_harmony":count("harmony_refs"),"duplicate_index_records":count("duplicate_index"),"import_issues":count("import_issues"),"observed_tests":count("ir_validation")}),
    )
}
pub fn export_issues(path: &Path, dest: &Path) -> Result<usize> {
    use std::io::Write;
    let db = open(path)?;
    if !has_table(&db, "import_issues") {
        return Err("Catalog has no recorded import issues table".into());
    }
    let mut q = db
        .prepare(
            "SELECT source,revision,path,reason,original FROM import_issues ORDER BY source,path",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = q.query([]).map_err(|e| e.to_string())?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(dest).map_err(|e| e.to_string())?);
    let mut n = 0;
    while let Some(r) = rows.next().map_err(|e| e.to_string())? {
        let v = (0..5)
            .map(|i| r.get::<_, String>(i).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>>>()?;
        writeln!(
            out,
            "{}",
            json!({"source":v[0],"revision":v[1],"path":v[2],"reason":v[3],"original":v[4]})
        )
        .map_err(|e| e.to_string())?;
        n += 1;
    }
    out.flush().map_err(|e| e.to_string())?;
    Ok(n)
}
fn observation_keys(m: &Model, c: &Value) -> Result<(String, String, String)> {
    use sha2::{Digest, Sha256};
    let (kind, payload) = crate::catalog::encode(c)?;
    if kind != 0 || m.source == "synthetic-demo" {
        return Err("Observation requires a real executable IR command".into());
    }
    let id = m.original["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{:x}", Sha256::digest(format!("{}:{}", m.source, m.path))));
    let signal = format!("{:x}", Sha256::digest(payload));
    let cmd = c["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}:{signal}", c["name"].as_str().unwrap_or("Command")));
    Ok((id, cmd, signal))
}
pub fn observations(path: &Path, m: &Model) -> Result<Vec<Option<String>>> {
    if !path.exists() {
        return Ok(vec![None; m.commands.len()]);
    }
    let db = open(path)?;
    if !has_table(&db, "ir_validation") {
        return Ok(vec![None; m.commands.len()]);
    }
    let mut stmt = db
        .prepare("SELECT result FROM ir_validation WHERE model=?1 AND command=?2 AND signal=?3")
        .map_err(|e| e.to_string())?;
    Ok(m.commands
        .iter()
        .map(|c| {
            observation_keys(m, c)
                .ok()
                .and_then(|(a, b, c)| stmt.query_row(params![a, b, c], |r| r.get(0)).ok())
        })
        .collect())
}
pub fn record_observation(path: &Path, m: &Model, c: &Value, result: &str) -> Result<()> {
    if !matches!(result, "responded" | "no response") {
        return Err("Invalid observation".into());
    }
    let (model, cmd, signal) = observation_keys(m, c)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE IF NOT EXISTS ir_validation(model TEXT,command TEXT,signal TEXT,result TEXT,checked TEXT,PRIMARY KEY(model,command,signal));").map_err(|e|e.to_string())?;
    db.execute("INSERT OR REPLACE INTO ir_validation VALUES (?1,?2,?3,?4,strftime('%Y-%m-%dT%H:%M:%fZ','now'))",params![model,cmd,signal,result]).map_err(|e|e.to_string())?;
    Ok(())
}
fn harmony_read(root: &Path, rel: &str) -> Result<Value> {
    if rel.starts_with('/')
        || rel.contains('\\')
        || rel.split('/').any(|p| p == ".." || p.is_empty())
    {
        return Err("Invalid Harmony reference path".into());
    }
    let raw = if root.is_dir() {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let file = root.join(rel).canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(root)
            || file.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024
        {
            return Err("Harmony file outside archive or too large".into());
        }
        std::fs::read(file).map_err(|e| e.to_string())?
    } else {
        let file = std::fs::File::open(root).map_err(|_| {
            "Harmony source archive unavailable; remount its ZIP or folder".to_owned()
        })?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 2 * 1024 * 1024 * 1024 {
            return Err("Harmony archive exceeds 2 GiB".into());
        }
        let mut z = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        if z.len() > 600000 {
            return Err("Harmony archive entry limit".into());
        }
        let manifests: Vec<_> = z
            .file_names()
            .filter(|n| {
                *n == "manifest.json"
                    || (n.ends_with("/manifest.json") && n.matches('/').count() == 1)
            })
            .map(|n| n.trim_end_matches("manifest.json").to_owned())
            .collect();
        if manifests.len() != 1 {
            return Err("Expected one Harmony manifest".into());
        }
        let mut f = z
            .by_name(&format!("{}{rel}", manifests[0]))
            .map_err(|e| e.to_string())?;
        if f.size() > 16 * 1024 * 1024 {
            return Err("Harmony code set too large".into());
        }
        let mut b = vec![];
        (&mut f)
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut b)
            .map_err(|e| e.to_string())?;
        b
    };
    serde_json::from_slice(raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw))
        .map_err(|e| e.to_string())
}
pub fn get(path: &Path, id: &str, root_override: Option<&Path>) -> Result<Model> {
    let db = open(path)?;
    let mut m=db.query_row("SELECT brand,model,category,source,path,commands,revision,license FROM models WHERE id=?1",[id],|r|{
        let cmd:String=r.get(5)?;let brand:String=r.get(0)?;let model:String=r.get(1)?;let category:String=r.get(2)?;let source:String=r.get(3)?;let rel:String=r.get(4)?;let revision:String=r.get(6)?;let license:String=r.get(7)?;
        Ok((Model{brand,model,category,source,path:format!("{id} · {rel}"),commands:vec![],original:json!({"id":id,"path":rel,"revision":revision,"license":license})},cmd))
    }).map_err(|e|e.to_string())?;
    if m.1.len() > 16 * 1024 * 1024 {
        return Err("Code set exceeds size limit".into());
    }
    m.0.commands = serde_json::from_str(&m.1).map_err(|e| e.to_string())?;
    if m.0.commands.is_empty() {
        let (rel,root):(String,String)=db.query_row("SELECT codeset,root FROM harmony_refs JOIN models ON harmony_refs.id=models.id JOIN harmony_mounts ON models.source=harmony_mounts.source WHERE harmony_refs.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|e|format!("Code set unavailable: {e}"))?;
        let root = PathBuf::from(root);
        let root = if root.exists() {
            root
        } else {
            root_override.map(Path::to_path_buf).unwrap_or(root)
        };
        let data = harmony_read(&root, &rel)?;
        m.0.commands = crate::sources::harmony_records(&data)?;
    }
    Ok(m.0)
}
/// Index schema-2 Harmony archive references without extracting its code sets.
pub fn mount_harmony(root: &Path, dest: &Path) -> Result<usize> {
    mount_harmony_cancelable(root, dest, &std::sync::atomic::AtomicBool::new(false))
}
pub fn mount_harmony_cancelable(
    root: &Path,
    dest: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<usize> {
    mount_harmony_index(root, dest, cancel, false, None)
}
pub fn mount_harmony_managed(
    root: &Path,
    dest: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    revision: &str,
) -> Result<usize> {
    mount_harmony_index(root, dest, cancel, true, Some(revision))
}
fn mount_harmony_index(
    root: &Path,
    dest: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    managed: bool,
    revision: Option<&str>,
) -> Result<usize> {
    use sha2::{Digest, Sha256};
    let check = || crate::sources::check_cancel(cancel);
    check()?;
    let manifest = harmony_read(root, "manifest.json")?;
    if manifest["schemaVersion"] != 2 {
        return Err("Expected Harmony schema 2".into());
    }
    let parent = dest.parent().ok_or("Missing directory")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut db = Connection::open(dest).map_err(|e| e.to_string())?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE IF NOT EXISTS harmony_refs(id TEXT PRIMARY KEY,codeset TEXT); CREATE TABLE IF NOT EXISTS harmony_mounts(source TEXT PRIMARY KEY,root TEXT);").map_err(|e|e.to_string())?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL); CREATE TABLE IF NOT EXISTS import_issues(source TEXT,revision TEXT,path TEXT,reason TEXT,original TEXT); CREATE TABLE IF NOT EXISTS snapshots(source TEXT PRIMARY KEY,revision TEXT,imported TEXT,models INTEGER,commands INTEGER,rejected INTEGER,archive_sha256 TEXT); CREATE INDEX IF NOT EXISTS native_models_source ON models(source); CREATE INDEX IF NOT EXISTS native_models_brand ON models(brand COLLATE NOCASE); CREATE INDEX IF NOT EXISTS native_models_category ON models(category); CREATE INDEX IF NOT EXISTS duplicate_identity ON duplicate_index(identity,id);").map_err(|e|e.to_string())?;
    let source = if managed {
        "local-harmony:managed".to_owned()
    } else {
        format!("local-harmony:{}", root.display())
    };
    let revision = revision.map(str::to_owned).unwrap_or_else(|| {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&manifest).unwrap_or_default())
        )
    });
    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM duplicate_index WHERE id IN (SELECT id FROM models WHERE source=?1)",
        [&source],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM import_issues WHERE source=?1", [&source])
        .map_err(|e| e.to_string())?;
    // Replace only the matching mounted source, atomically after a full scan.
    tx.execute(
        "DELETE FROM harmony_refs WHERE id IN (SELECT id FROM models WHERE source=?1)",
        [&source],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM models WHERE source=?1", [&source])
        .map_err(|e| e.to_string())?;
    let mut count = 0usize;
    let mut rejected = 0usize;
    {
        let mut ins=tx.prepare("INSERT OR REPLACE INTO models VALUES (?1,?2,?3,?4,?5,?6,?7,'[]','','User-supplied Harmony archive')").map_err(|e|e.to_string())?;
        let mut refs = tx
            .prepare("INSERT OR REPLACE INTO harmony_refs VALUES (?1,?2)")
            .map_err(|e| e.to_string())?;
        let mut dup = tx
            .prepare("INSERT OR REPLACE INTO duplicate_index VALUES (?1,?2)")
            .map_err(|e| e.to_string())?;
        // Cache the set of code-set paths, not decoded IR signals. A device
        // with a dangling reference must not appear as a usable result.
        let zip_codes = if root.is_dir() {
            None
        } else {
            let z = zip::ZipArchive::new(std::fs::File::open(root).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let prefix = z
                .file_names()
                .find(|n| {
                    *n == "manifest.json"
                        || (n.ends_with("/manifest.json") && n.matches('/').count() == 1)
                })
                .ok_or("Missing manifest")?
                .trim_end_matches("manifest.json")
                .to_owned();
            Some(
                z.file_names()
                    .filter_map(|n| n.strip_prefix(&prefix))
                    .filter(|n| n.starts_with("codesets/") && n.ends_with(".json"))
                    .map(str::to_owned)
                    .collect::<std::collections::HashSet<_>>(),
            )
        };
        let mut add = |rel: &str, data: Value| -> Result<()> {
            check()?;
            if count + rejected >= 500000 {
                return Err("Harmony device count exceeds limit".into());
            }
            let brand = data["manufacturer"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.len() <= 200);
            let model = data["model"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.len() <= 200);
            let code = data["codeset"].as_str().filter(|c| {
                c.starts_with("codesets/")
                    && c.ends_with(".json")
                    && !c.contains("..")
                    && !c.contains(['\\', ':'])
                    && c.split('/').all(|p| !p.is_empty() && p != ".")
            });
            let valid = code.is_some_and(|c| {
                zip_codes
                    .as_ref()
                    .map_or_else(|| root.join(c).is_file(), |set| set.contains(c))
            });
            if brand.is_none() || model.is_none() || !valid {
                rejected += 1;
                if rejected <= 1000 {
                    tx.execute(
                        "INSERT INTO import_issues VALUES (?1,?2,?3,?4,'')",
                        params![
                            source,
                            revision,
                            rel,
                            "Invalid manufacturer/model or missing Harmony code set"
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                }
                return Ok(());
            }
            let (brand, model, code) = (brand.unwrap(), model.unwrap(), code.unwrap());
            let id = if managed {
                format!(
                    "{:x}",
                    Sha256::digest(
                        serde_json::to_vec(&json!([source, rel])).map_err(|e| e.to_string())?
                    )
                )[..32]
                    .to_owned()
            } else {
                format!("{source}:{rel}")
            };
            let category = match data["deviceType"].as_u64() {
                Some(1) => "TVs",
                Some(2) => "VCRs",
                Some(3) => "CD",
                Some(4) => "DVD",
                _ => "Other Harmony equipment",
            };
            ins.execute(params![id, source, revision, rel, category, brand, model])
                .map_err(|e| e.to_string())?;
            refs.execute(params![id, code]).map_err(|e| e.to_string())?;
            dup.execute(params![id, harmony_identity(brand, model, code)])
                .map_err(|e| e.to_string())?;
            count += 1;
            Ok(())
        };
        if root.is_dir() {
            for dir in std::fs::read_dir(root.join("devices")).map_err(|e| e.to_string())? {
                check()?;
                let dir = dir.map_err(|e| e.to_string())?;
                if !dir.file_type().map_err(|e| e.to_string())?.is_dir() {
                    continue;
                }
                for f in std::fs::read_dir(dir.path()).map_err(|e| e.to_string())? {
                    check()?;
                    let f = f.map_err(|e| e.to_string())?;
                    if f.file_name() == "index.json"
                        || f.path().extension().is_none_or(|x| x != "json")
                    {
                        continue;
                    }
                    let rel = format!(
                        "devices/{}/{}",
                        dir.file_name().to_string_lossy(),
                        f.file_name().to_string_lossy()
                    );
                    if let Ok(v) = harmony_read(root, &rel) {
                        add(&rel, v)?;
                    }
                }
            }
        } else {
            let mut z = zip::ZipArchive::new(std::fs::File::open(root).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let prefix = z
                .file_names()
                .find(|n| {
                    *n == "manifest.json"
                        || (n.ends_with("/manifest.json") && n.matches('/').count() == 1)
                })
                .unwrap()
                .trim_end_matches("manifest.json")
                .to_owned();
            for i in 0..z.len() {
                check()?;
                let mut f = z.by_index(i).map_err(|e| e.to_string())?;
                let name = f.name().to_owned();
                let Some(rel) = name.strip_prefix(&prefix) else {
                    continue;
                };
                if !rel.starts_with("devices/")
                    || rel.matches('/').count() != 2
                    || !rel.ends_with(".json")
                    || rel.ends_with("/index.json")
                    || f.size() > 16 * 1024 * 1024
                {
                    continue;
                }
                let mut b = vec![];
                if (&mut f)
                    .take(16 * 1024 * 1024 + 1)
                    .read_to_end(&mut b)
                    .is_ok()
                {
                    if let Ok(v) = serde_json::from_slice(&b) {
                        add(rel, v)?;
                    }
                }
            }
        }
    }
    check()?;
    if count == 0 {
        return Err("No usable Harmony device references".into());
    }
    tx.execute(
        "INSERT OR REPLACE INTO harmony_mounts VALUES (?1,?2)",
        params![source, root.to_string_lossy()],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("INSERT OR REPLACE INTO snapshots VALUES (?1,?2,strftime('%Y-%m-%dT%H:%M:%fZ','now'),?3,0,?4,'')",params![source,revision,count,rejected]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(count)
}

fn harmony_identity(brand: &str, model: &str, code: &str) -> String {
    use sha2::{Digest, Sha256};
    // Same declared device identity and shared archive code-set reference.
    // This is not an equivalence claim across unrelated names.
    format!(
        "{:x}",
        Sha256::digest(
            serde_json::to_vec(&json!([
                crate::studio_tools::casefold(brand),
                crate::studio_tools::casefold(model),
                code
            ]))
            .unwrap_or_default()
        )
    )
}

/// Make locally imported records searchable in the indexed catalog without
/// replacing a downloaded source, existing record, or original JSON file.
pub fn index_imported(
    path: &Path,
    models: &[Model],
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<usize> {
    use sha2::{Digest, Sha256};
    crate::sources::check_cancel(cancel)?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut db = Connection::open(path).map_err(|e| e.to_string())?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE IF NOT EXISTS duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL); CREATE INDEX IF NOT EXISTS duplicate_identity ON duplicate_index(identity,id); CREATE INDEX IF NOT EXISTS native_models_source ON models(source); CREATE INDEX IF NOT EXISTS native_models_brand ON models(brand COLLATE NOCASE); CREATE INDEX IF NOT EXISTS native_models_category ON models(category);").map_err(|e|e.to_string())?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0;
    for m in models {
        crate::sources::check_cancel(cancel)?;
        if m.source == "synthetic-demo" || m.commands.is_empty() || m.commands.len() > 4096 {
            continue;
        }
        // An opened indexed model is already available; do not create a second
        // record merely because the user viewed it.
        if let Some(id) = m.original["id"].as_str() {
            let existing: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM models WHERE id=?1 AND source=?2)",
                    params![id, m.source],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if existing {
                continue;
            }
        }
        let commands = serde_json::to_string(&m.commands).map_err(|e| e.to_string())?;
        if commands.len() > 16 * 1024 * 1024 {
            return Err(
                "Imported model exceeds catalog record limit; previous index retained".into(),
            );
        }
        let source = format!("local-studio:{}", m.source);
        let id = format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&json!([
                    source, m.path, m.brand, m.model, m.category, m.commands
                ]))
                .map_err(|e| e.to_string())?
            )
        );
        let names = m
            .commands
            .iter()
            .filter_map(|c| c["name"].as_str())
            .map(crate::discovery::command_terms)
            .collect::<Vec<_>>()
            .join(" ");
        let category = crate::discovery::category(&m.category);
        let n = tx
            .execute(
                "INSERT OR IGNORE INTO models VALUES (?1,?2,'local-import',?3,?4,?5,?6,?7,?8,?9)",
                params![
                    id,
                    source,
                    m.path,
                    category,
                    m.brand,
                    m.model,
                    commands,
                    names,
                    m.original["license"]
                        .as_str()
                        .unwrap_or("User-provided local IR; review rights")
                ],
            )
            .map_err(|e| e.to_string())?;
        let mut normalized = m.clone();
        normalized.category = category;
        tx.execute(
            "INSERT OR IGNORE INTO duplicate_index VALUES (?1,?2)",
            params![id, crate::studio_tools::duplicate_identity(&normalized)],
        )
        .map_err(|e| e.to_string())?;
        count += n;
    }
    crate::sources::check_cancel(cancel)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(count)
}

/// Repair stale native source metadata without re-downloading or changing any
/// model ID, command JSON, code-set reference, or validation history.
pub fn rebuild_discovery_index(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<usize> {
    crate::sources::check_cancel(cancel)?;
    let mut db = Connection::open(path).map_err(|e| e.to_string())?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL); CREATE INDEX IF NOT EXISTS duplicate_identity ON duplicate_index(identity,id); CREATE INDEX IF NOT EXISTS native_models_source ON models(source); CREATE INDEX IF NOT EXISTS native_models_brand ON models(brand COLLATE NOCASE); CREATE INDEX IF NOT EXISTS native_models_category ON models(category);").map_err(|e|e.to_string())?;
    let harmony = has_table(&db, "harmony_refs");
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0;
    {
        let mut q=tx.prepare("SELECT id,source,path,brand,model,category,commands FROM models WHERE source LIKE 'native-%' OR source LIKE 'local-native-%' ORDER BY id").map_err(|e|e.to_string())?;
        let mut rows = q.query([]).map_err(|e| e.to_string())?;
        let mut update = tx
            .prepare("UPDATE models SET brand=?2,model=?3,category=?4,command_names=?5 WHERE id=?1")
            .map_err(|e| e.to_string())?;
        let mut dup = tx
            .prepare("INSERT OR REPLACE INTO duplicate_index VALUES (?1,?2)")
            .map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            crate::sources::check_cancel(cancel)?;
            let id: String = row.get(0).map_err(|e| e.to_string())?;
            let source: String = row.get(1).map_err(|e| e.to_string())?;
            let path: String = row.get(2).map_err(|e| e.to_string())?;
            let key = source
                .trim_start_matches("local-")
                .trim_start_matches("native-")
                .split(':')
                .next()
                .unwrap_or("");
            let Some(rel) = crate::source_metadata::accepted_entry(key, &path, false)
                .filter(|_| {
                    // Old downloaded ZIP paths have an immutable GitHub root.
                    !path.split('/').next().is_some_and(|p| {
                        p.rsplit_once('-').is_some_and(|(_, v)| {
                            v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                    })
                })
                .or_else(|| crate::source_metadata::accepted_entry(key, &path, true))
            else {
                continue;
            };
            let raw: String = row.get(6).map_err(|e| e.to_string())?;
            if raw.len() > 16 * 1024 * 1024 {
                return Err("Oversized catalog record; previous index retained".into());
            }
            let mut m = Model {
                brand: row.get(3).map_err(|e| e.to_string())?,
                model: row.get(4).map_err(|e| e.to_string())?,
                category: row.get(5).map_err(|e| e.to_string())?,
                source: source.clone(),
                path: path.clone(),
                commands: serde_json::from_str(&raw).map_err(|e| e.to_string())?,
                original: json!({}),
            };
            if key == "jp1" {
                if let Ok((category, brand, model)) =
                    crate::source_metadata::jp1_identity(rel, &m.model, "")
                {
                    m.category = category;
                    m.brand = brand;
                    m.model = model;
                }
            } else {
                crate::source_metadata::classify(key, rel, &mut m);
            }
            update
                .execute(params![
                    id,
                    m.brand,
                    m.model,
                    m.category,
                    m.commands
                        .iter()
                        .filter_map(|c| c["name"].as_str())
                        .map(crate::discovery::command_terms)
                        .collect::<Vec<_>>()
                        .join(" ")
                ])
                .map_err(|e| e.to_string())?;
            dup.execute(params![id, crate::studio_tools::duplicate_identity(&m)])
                .map_err(|e| e.to_string())?;
            count += 1;
        }
        if harmony {
            let mut q=tx.prepare("SELECT models.id,brand,model,codeset FROM models JOIN harmony_refs ON models.id=harmony_refs.id").map_err(|e|e.to_string())?;
            let mut rows = q.query([]).map_err(|e| e.to_string())?;
            while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                crate::sources::check_cancel(cancel)?;
                let id: String = row.get(0).map_err(|e| e.to_string())?;
                let brand: String = row.get(1).map_err(|e| e.to_string())?;
                let model: String = row.get(2).map_err(|e| e.to_string())?;
                let code: String = row.get(3).map_err(|e| e.to_string())?;
                // Do not rewrite existing Python group identities.
                tx.execute(
                    "INSERT OR IGNORE INTO duplicate_index VALUES (?1,?2)",
                    params![id, harmony_identity(&brand, &model, &code)],
                )
                .map_err(|e| e.to_string())?;
                count += 1;
            }
        }
    }
    crate::sources::check_cancel(cancel)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn coverage(path: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<Value> {
    use sha2::{Digest, Sha256};
    use std::collections::{BTreeMap, HashSet};
    crate::sources::check_cancel(cancel)?;
    let db = open(path)?;
    let mut stmt=db.prepare("SELECT source,brand,category,model,commands FROM models WHERE source<>'synthetic-demo' AND commands<>'[]'").map_err(|e|e.to_string())?;
    let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
    let mut signals = HashSet::new();
    let mut sets = HashSet::new();
    let mut total = 0usize;
    let mut playable = 0usize;
    let mut sets_count = 0usize;
    let mut kinds = BTreeMap::<String, usize>::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        crate::sources::check_cancel(cancel)?;
        let raw: String = row.get(4).map_err(|e| e.to_string())?;
        if raw.len() > 16 * 1024 * 1024 {
            return Err("Oversized catalog command set".into());
        }
        let commands: Vec<Value> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let mut fingerprints = vec![];
        for command in commands {
            total += 1;
            *kinds
                .entry(command["kind"].as_str().unwrap_or("unknown").into())
                .or_default() += 1;
            // Compare exact stored representations for inferred timing and
            // nonexecutable records. Do not guess equivalent signals.
            let v = match crate::catalog::encode(&command) {
                Ok((k, b)) => {
                    playable += 1;
                    if command.get("carrier_source").is_none()
                        && command.get("harmony_protocol").is_none()
                    {
                        Some((k, b))
                    } else {
                        None
                    }
                }
                Err(_) => None,
            };
            let key = if let Some((kind, payload)) = v {
                let mut data = vec![kind as u8];
                data.extend(payload);
                Sha256::digest(data)
            } else {
                let mut c = command.clone();
                if let Some(o) = c.as_object_mut() {
                    for k in ["id", "name", "lirc_original_name"] {
                        o.remove(k);
                    }
                }
                let mut data = vec![255];
                data.extend(serde_json::to_vec(&c).map_err(|e| e.to_string())?);
                Sha256::digest(data)
            };
            if signals.len() > 2_000_000 {
                return Err("Coverage exceeds 2 million unique signals; no data changed".into());
            }
            signals.insert(<[u8; 32]>::from(key));
            fingerprints.push(<[u8; 32]>::from(key));
        }
        fingerprints.sort();
        fingerprints.dedup();
        let mut digest = Sha256::new();
        for v in fingerprints {
            digest.update(v);
        }
        sets.insert(<[u8; 32]>::from(digest.finalize()));
        sets_count += 1;
    }
    let mut report = diagnostics(path)?;
    report["materialized_code_sets"] = json!(sets_count);
    report["commands"] = json!(total);
    report["transferable_commands"] = json!(playable);
    report["catalog_only_commands"] = json!(total - playable);
    report["unique_signals"] = json!(signals.len());
    report["duplicate_command_occurrences"] = json!(total - signals.len());
    report["duplicate_code_set_occurrences"] = json!(sets_count - sets.len());
    report["record_kinds"] = json!(kinds);
    report["note"]=json!("Deferred Harmony code sets are not expanded. Exact executable signals or stored reference records only.");
    Ok(report)
}

#[cfg(test)]
mod backup_tests {
    use super::*;
    fn fixture(path: &Path, model: &str) {
        let db = Connection::open(path).unwrap();
        db.execute_batch("CREATE TABLE models(id TEXT PRIMARY KEY,source TEXT,revision TEXT,path TEXT,category TEXT,brand TEXT,model TEXT,commands TEXT,command_names TEXT,license TEXT); CREATE TABLE extra (note TEXT); INSERT INTO extra VALUES ('source metadata');").unwrap();
        db.execute("INSERT INTO models VALUES ('id','fixture','rev','path','TV','Test',?1,'[]','','terms')", [model]).unwrap();
    }
    #[test]
    fn library_transport_filters_before_count_and_duplicate_grouping() {
        use crate::discovery::{Search, Transport};
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("library.db");
        fixture(&path, "IR");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE duplicate_index(id TEXT PRIMARY KEY,identity TEXT NOT NULL)").unwrap();
        for n in 0..105 {
            db.execute("INSERT INTO models VALUES (?1,'fixture','rev','path','TV','Test',?2,'[]','Power','terms')", params![format!("ir{n:03}"),format!("IR {n:03}")]).unwrap();
        }
        for (id, source, category) in [
            ("hid-a", crate::ble_hid::SOURCE, "BLE HID"),
            ("hid-b", "local-studio:picorem-ble-hid", "BLE HID"),
            ("hid-c", "other-source", "BLE HID"),
            ("mqtt-a", crate::mqtt::SOURCE, "MQTT"),
            ("mqtt-b", "local-studio:picorem-mqtt", "Imported"),
            ("mqtt-c", "custom", "MQTT"),
        ] {
            db.execute("INSERT INTO models VALUES (?1,?2,'rev','path',?3,'Test','BLE','[]','Power','terms')", params![id,source,category]).unwrap();
        }
        db.execute_batch("INSERT INTO duplicate_index VALUES ('id','shared'),('hid-a','shared'),('hid-b','shared')").unwrap();
        drop(db);
        let ir = Search { transport: Transport::Infrared, collapse:true, ..Default::default() };
        let page=discover(&path,&ir).unwrap();
        assert_eq!(page.count,106);
        assert_eq!(page.rows.len(),100);
        assert!(page.rows.iter().all(|r| ir.transport.accepts(&r.source,&r.category)));
        let second=discover(&path,&Search {offset:100,..ir.clone()}).unwrap();
        assert_eq!(second.rows.len(),6);
        let ble=Search {transport:Transport::Bluetooth,..ir.clone()};
        let page=discover(&path,&ble).unwrap();
        assert_eq!(page.count,2);
        assert!(page.rows.iter().all(|r| ble.transport.accepts(&r.source,&r.category)));
        assert_eq!(discover(&path,&Search {collapse:false,..ble.clone()}).unwrap().count,3);
        assert_eq!(discover(&path,&Search {query:"Power".into(),..ble}).unwrap().count,2);
        let mq=Search {transport:Transport::Mqtt,query:"Power".into(),..ir.clone()};
        let page=discover(&path,&mq).unwrap();
        assert_eq!(page.count,3);
        assert!(page.rows.iter().all(|r| mq.transport.accepts(&r.source,&r.category)));
        assert_eq!(discover(&path,&Search {collapse:true,..Default::default()}).unwrap().count,110);
    }

    #[test]
    fn snapshot_retains_all_tables_and_previous_database() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("source.db");
        let dst = d.path().join("destination.db");
        fixture(&src,"Source");
        fixture(&dst,"Original");
        let report = backup_index(&src,&dst).unwrap();
        assert_eq!(report.models,1);
        let before: String = open(&report.previous.unwrap()).unwrap().query_row("SELECT model FROM models",[],|r|r.get(0)).unwrap();
        assert_eq!(before,"Original");
        let db = open(&dst).unwrap();
        let note: String = db.query_row("SELECT note FROM extra",[],|r|r.get(0)).unwrap();
        assert_eq!(note,"source metadata");
        assert_eq!(db.query_row("SELECT model FROM models",[],|r|r.get::<_,String>(0)).unwrap(),"Source");
        assert!(backup_index(&src,&src).is_err());
    }
    #[test]
    fn invalid_source_leaves_destination_intact() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("bad.db");
        let dst = d.path().join("destination.db");
        Connection::open(&src).unwrap().execute_batch("CREATE TABLE models(id TEXT);").unwrap();
        fixture(&dst,"Keep");
        let before = std::fs::read(&dst).unwrap();
        assert!(backup_index(&src,&dst).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(),before);
    }
}
