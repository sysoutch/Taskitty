//! Workspace-local, content-addressed attachment objects.
//!
//! This is deliberately opt-in: legacy Unity/Taskitty databases retain their
//! embedded BLOBs until an explicit migration calls migrate_embedded_blobs.
//! Managed keys use taskitty-assets/<sha256>; the actual object lives beside
//! the workspace and is never resolved from an arbitrary user-provided path.

use rusqlite::{params, Connection, Error};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const MANAGED_PREFIX: &str = "taskitty-assets/";
const MANAGED_MARKER: &str = ".managed";

fn io_error(error: std::io::Error) -> Error { Error::ToSqlConversionFailure(Box::new(error)) }
pub fn hash(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }
pub fn managed_key(bytes: &[u8]) -> String { format!("{MANAGED_PREFIX}{}", hash(bytes)) }
pub fn managed_hash(key: &str) -> Option<&str> {
    let hash = key.strip_prefix(MANAGED_PREFIX)?;
    (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some(hash)
}
fn root(conn: &Connection) -> Result<PathBuf, Error> {
    let path = conn.path().ok_or(Error::InvalidQuery)?;
    let parent = Path::new(path).parent().ok_or(Error::InvalidQuery)?;
    Ok(parent.join(".taskitty-assets"))
}
fn object_path(conn: &Connection, hash: &str) -> Result<PathBuf, Error> { Ok(root(conn)?.join(hash)) }
fn put(conn: &Connection, bytes: &[u8]) -> Result<String, Error> {
    let key = managed_key(bytes); let hash = managed_hash(&key).ok_or(Error::InvalidQuery)?;
    let path = object_path(conn, hash)?; let dir = path.parent().ok_or(Error::InvalidQuery)?;
    std::fs::create_dir_all(dir).map_err(io_error)?;
    if path.exists() { return Ok(key); }
    let temp = dir.join(format!(".{hash}.tmp"));
    std::fs::write(&temp, bytes).map_err(io_error)?;
    if let Err(error) = std::fs::rename(&temp, &path) { let _ = std::fs::remove_file(&temp); if !path.exists() { return Err(io_error(error)); } }
    Ok(key)
}

/// A workspace becomes filesystem-backed only through the explicit migration.
/// The marker also preserves that decision for a workspace which had no legacy
/// attachments at migration time.
pub fn uses_managed_storage(conn: &Connection) -> Result<bool, Error> {
    if root(conn)?.join(MANAGED_MARKER).is_file() {
        return Ok(true);
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachment WHERE file IS NULL AND filePath LIKE 'taskitty-assets/%')",
        [],
        |row| row.get(0),
    )
}

/// Writes a new verified sidecar object for a workspace that has opted into
/// filesystem-backed attachments.
pub fn store_new(conn: &Connection, bytes: &[u8]) -> Result<String, Error> {
    put(conn, bytes)
}

/// Returns legacy BLOB bytes unchanged, or reads and verifies a managed object.
pub fn read(conn: &Connection, embedded: Option<Vec<u8>>, key: &str) -> Result<Option<Vec<u8>>, Error> {
    if let Some(bytes) = embedded { return Ok(Some(bytes)); }
    let Some(expected_hash) = managed_hash(key) else { return Ok(None); };
    let bytes = std::fs::read(object_path(conn, expected_hash)?).map_err(io_error)?;
    if hash(&bytes) != expected_hash { return Err(Error::InvalidQuery); }
    Ok(Some(bytes))
}

/// Reads every migrated object currently referenced by this SQLite workspace.
/// The returned digest is derived from the managed key and each file is
/// re-verified before a caller uploads it to a shared service.
pub fn managed_objects(conn: &Connection) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let keys: Vec<String> = conn
        .prepare("SELECT filePath FROM attachment WHERE file IS NULL AND filePath LIKE 'taskitty-assets/%'")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut objects = Vec::with_capacity(keys.len());
    for key in keys {
        let hash = managed_hash(&key).ok_or(Error::InvalidQuery)?;
        let bytes = read(conn, None, &key)?.ok_or(Error::InvalidQuery)?;
        objects.push((hash.to_string(), bytes));
    }
    objects.sort_by(|left, right| left.0.cmp(&right.0));
    objects.dedup_by(|left, right| left.0 == right.0);
    Ok(objects)
}

/// Digests of managed objects this workspace references but does not hold in
/// its sidecar folder, e.g. an online cache whose attachments were uploaded
/// from another folder or device.
pub fn missing_managed_hashes(conn: &Connection) -> Result<Vec<String>, Error> {
    let keys: Vec<String> = conn
        .prepare("SELECT DISTINCT filePath FROM attachment WHERE file IS NULL AND filePath LIKE 'taskitty-assets/%'")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut missing = Vec::new();
    for key in keys {
        let hash = managed_hash(&key).ok_or(Error::InvalidQuery)?;
        if !object_path(conn, hash)?.is_file() {
            missing.push(hash.to_string());
        }
    }
    Ok(missing)
}

/// Stores bytes obtained elsewhere (upload source, shared service) only when
/// they hash to the digest the workspace expects.
pub fn store_verified(conn: &Connection, expected_hash: &str, bytes: &[u8]) -> Result<(), Error> {
    if hash(bytes) != expected_hash {
        return Err(Error::InvalidQuery);
    }
    put(conn, bytes).map(|_| ())
}

/// Explicitly moves embedded bytes into atomic SHA-256 objects and only then
/// clears each BLOB. Callers must make a database backup before this operation.
pub fn migrate_embedded_blobs(conn: &mut Connection) -> Result<usize, Error> {
    let asset_root = root(conn)?;
    std::fs::create_dir_all(&asset_root).map_err(io_error)?;
    let rows: Vec<(i64, Vec<u8>)> = {
        let mut statement = conn.prepare("SELECT id,file FROM attachment WHERE file IS NOT NULL AND length(file)>0")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut updates=Vec::with_capacity(rows.len()); for (id,bytes) in rows { updates.push((id,put(conn,&bytes)?)); }
    let tx=conn.transaction()?; for (id,key) in &updates { tx.execute("UPDATE attachment SET file=NULL,filePath=? WHERE id=?",params![key,id])?; } tx.commit()?;
    std::fs::write(asset_root.join(MANAGED_MARKER), b"Taskitty managed attachment storage\n").map_err(io_error)?;
    Ok(updates.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_moves_bytes_to_verified_sidecar_object() {
        let unique = format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let path = std::env::temp_dir().join(format!("taskitty-asset-test-{unique}.sqlite"));
        let mut db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE attachment (id INTEGER PRIMARY KEY,file BLOB,filePath TEXT); INSERT INTO attachment (file,filePath) VALUES (X'89504E47','');").unwrap();
        assert_eq!(migrate_embedded_blobs(&mut db).unwrap(), 1);
        let (bytes, key):(Option<Vec<u8>>,String)=db.query_row("SELECT file,filePath FROM attachment WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert!(bytes.is_none());
        assert!(uses_managed_storage(&db).unwrap());
        assert_eq!(read(&db, None, &key).unwrap().unwrap(), vec![0x89,0x50,0x4e,0x47]);
        assert_eq!(managed_objects(&db).unwrap(), vec![(hash(&[0x89,0x50,0x4e,0x47]), vec![0x89,0x50,0x4e,0x47])]);
        assert!(missing_managed_hashes(&db).unwrap().is_empty());
        let new_key = store_new(&db, b"new managed attachment").unwrap();
        assert_eq!(read(&db, None, &new_key).unwrap().unwrap(), b"new managed attachment");
        // A snapshot copied elsewhere references objects its folder lacks.
        let missing_hash = hash(b"from another device");
        db.execute("INSERT INTO attachment (file,filePath) VALUES (NULL,?)", [format!("{MANAGED_PREFIX}{missing_hash}")]).unwrap();
        assert_eq!(missing_managed_hashes(&db).unwrap(), vec![missing_hash.clone()]);
        assert!(store_verified(&db, &missing_hash, b"tampered bytes").is_err());
        store_verified(&db, &missing_hash, b"from another device").unwrap();
        assert!(missing_managed_hashes(&db).unwrap().is_empty());
        drop(db);
        let _=std::fs::remove_file(&path);
        let _=std::fs::remove_dir_all(path.parent().unwrap().join(".taskitty-assets"));
    }
}
