//! Immutable analytical generations with one writer and recoverable fixed-path projection.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, String>;
fn read(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic(path, bytes, false)
}

/// Write bytes to a flushed candidate beside path, then move it into place: by rename, which replaces
/// an existing file, or when `once` by hard link, which refuses one. Readers never see a partial file;
/// a failed write leaves the previous file and no candidate.
pub fn atomic(path: &Path, bytes: &[u8], once: bool) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let name = path.file_name().ok_or_else(|| format!("{}: no file name", path.display()))?;
    let temporary = path.with_file_name(format!(
        ".{}.{}-{}.candidate",
        name.to_string_lossy(),
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| format!("{}: {e}", temporary.display()))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    // Windows refuses to replace a file that another process (a reader, a virus scanner) holds open
    // for a moment; a few short retries cover that without hiding a lasting failure.
    let replace = || {
        let mut tries = 0;
        loop {
            match fs::rename(&temporary, path) {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                r => return r,
            }
        }
    };
    let placed = written.and_then(|()| if once { fs::hard_link(&temporary, path) } else { replace() });
    if once || placed.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    placed.map_err(|e| format!("{}: {e}", path.display()))
}

/// The `[[package]]` entries of a Cargo.lock that the packages named in roots reach through their
/// dependency lists (dev and build dependencies included), sorted by name and version, one entry per
/// paragraph. A certificate that hashes this instead of the whole lock stays valid when the lock changes
/// only outside its closure. Fails when a root or a dependency is missing or ambiguous.
pub fn lock_closure(lock: &str, roots: &[&str]) -> Result<String> {
    struct Entry<'a> {
        name: &'a str,
        version: &'a str,
        deps: Vec<&'a str>,
        text: String,
    }
    let lock = lock.replace("\r\n", "\n");
    let mut entries = Vec::new();
    for block in lock.split("[[package]]\n").skip(1) {
        let (mut name, mut version, mut deps, mut text, mut list) = ("", "", Vec::new(), String::new(), false);
        for line in block.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
            text.push_str(line);
            text.push('\n');
            if list {
                match line.trim().strip_prefix('"').and_then(|l| l.strip_suffix("\",")) {
                    Some(d) => deps.push(d),
                    None => list = line.trim() != "]",
                }
            } else if let Some(v) = line.strip_prefix("name = ") {
                name = v.trim_matches('"');
            } else if let Some(v) = line.strip_prefix("version = ") {
                version = v.trim_matches('"');
            } else {
                list = line == "dependencies = [";
            }
        }
        entries.push(Entry { name, version, deps, text });
    }
    let find = |spec: &str| -> Result<usize> {
        let mut parts = spec.split(' ');
        let (name, version) = (parts.next().unwrap_or(""), parts.next());
        let hits: Vec<usize> = (0..entries.len())
            .filter(|&i| entries[i].name == name && version.is_none_or(|v| entries[i].version == v))
            .collect();
        match hits[..] {
            [i] => Ok(i),
            _ => Err(format!("Cargo.lock: {} entries match {spec}", hits.len())),
        }
    };
    let mut seen = vec![false; entries.len()];
    let mut stack = roots.iter().map(|r| find(r)).collect::<Result<Vec<_>>>()?;
    while let Some(i) = stack.pop() {
        if !std::mem::replace(&mut seen[i], true) {
            for d in &entries[i].deps {
                stack.push(find(d)?);
            }
        }
    }
    let mut kept: Vec<&Entry> = (0..entries.len()).filter(|&i| seen[i]).map(|i| &entries[i]).collect();
    kept.sort_by(|a, b| (a.name, a.version).cmp(&(b.name, b.version)));
    Ok(kept.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join("\n"))
}

fn local(name: &str) -> Result<()> {
    if Path::new(name).components().count() != 1
        || !matches!(Path::new(name).components().next(), Some(std::path::Component::Normal(_)))
    {
        return Err("Invalid generation entry".into());
    }
    Ok(())
}

pub struct Generation {
    out: PathBuf,
    store: PathBuf,
    stage: PathBuf,
    id: String,
    _lock: File,
}
impl Generation {
    pub fn new(out: &Path, kind: &str) -> Result<Self> {
        let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let name =
            out.file_name().ok_or("Output directory needs a name")?.to_str().ok_or("Output name must be UTF-8")?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(parent.join(format!(".{name}.writer.lock")))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| format!("Output writer already active: {e}"))?;
        let store = parent.join(".releases").join(name).join(kind);
        fs::create_dir_all(&store).map_err(|e| e.to_string())?;
        let id = format!("{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let stage = store.join(&id).join("root");
        fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        let generation = Self { out: out.to_path_buf(), store, stage, id, _lock: lock };
        generation.recover()?;
        Ok(generation)
    }
    pub fn root(&self) -> &Path {
        &self.stage
    }
    pub fn require_new(&self) -> Result<()> {
        if self.out.exists() { Err("Run output already exists; choose a new directory".into()) } else { Ok(()) }
    }
    fn recover(&self) -> Result<()> {
        let path = self.store.join("pending.json");
        if !path.exists() {
            return Ok(());
        }
        let journal = read(&path)?;
        let id = journal["generation"].as_str().ok_or("Missing generation")?;
        local(id)?;
        let accepted = self.store.join("accepted.json");
        if !accepted.exists() || read(&accepted)?["generation"] != id {
            for row in journal["files"].as_array().ok_or("Missing projection inventory")? {
                let name = row["path"].as_str().ok_or("Missing projection path")?;
                local(name)?;
                if row["existed"] == true {
                    write(
                        &self.out.join(name),
                        &fs::read(self.store.join(id).join("rollback").join(name)).map_err(|e| e.to_string())?,
                    )?;
                } else if self.out.join(name).exists() {
                    fs::remove_file(self.out.join(name)).map_err(|e| e.to_string())?;
                }
            }
        }
        fs::remove_file(path).map_err(|e| e.to_string())
    }
    pub fn accept_new(self) -> Result<()> {
        self.require_new()?;
        fs::rename(&self.stage, &self.out).map_err(|e| e.to_string())
    }
    pub fn project(self) -> Result<()> {
        fs::create_dir_all(&self.out).map_err(|e| e.to_string())?;
        let mut names = fs::read_dir(&self.stage)
            .map_err(|e| e.to_string())?
            .map(|x| x.map(|e| e.file_name().to_string_lossy().into_owned()).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>>>()?;
        names.sort();
        let rollback = self.stage.parent().unwrap().join("rollback");
        fs::create_dir_all(&rollback).map_err(|e| e.to_string())?;
        let mut inventory = Vec::new();
        let mut hashes = serde_json::Map::new();
        for name in &names {
            local(name)?;
            let existed = self.out.join(name).exists();
            if existed {
                fs::copy(self.out.join(name), rollback.join(name)).map_err(|e| e.to_string())?;
            }
            inventory.push(json!({"path":name,"existed":existed}));
            hashes.insert(
                name.clone(),
                json!(format!("{:x}", Sha256::digest(fs::read(self.stage.join(name)).map_err(|e| e.to_string())?))),
            );
        }
        write(
            &self.store.join("pending.json"),
            &serde_json::to_vec(&json!({"generation":self.id,"files":inventory})).unwrap(),
        )?;
        let result = (|| {
            for name in &names {
                write(&self.out.join(name), &fs::read(self.stage.join(name)).map_err(|e| e.to_string())?)?;
            }
            write(
                &self.store.join("accepted.json"),
                &serde_json::to_vec(&json!({"generation":self.id,"root":self.stage,"sha256":hashes})).unwrap(),
            )
        })();
        match result {
            Ok(()) => {
                self.recover()?;
                fs::remove_dir_all(self.stage.parent().unwrap()).map_err(|e| e.to_string())
            }
            Err(e) => {
                self.recover()?;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> PathBuf {
        let base = std::env::var_os("PUBLICATION_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/publication-tests"));
        let root = base.join(format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }
    // The closure keeps what a root reaches, picks the named version, and ignores the rest of the lock.
    #[test]
    fn closure() {
        let lock = "version = 4\r\n\r\n[[package]]\r\nname = \"app\"\r\nversion = \"0.1.0\"\r\ndependencies = [\r\n \"lib\",\r\n \"dup 2.0.0\",\r\n]\r\n\r\n\
            [[package]]\r\nname = \"dup\"\r\nversion = \"1.0.0\"\r\nchecksum = \"a\"\r\n\r\n\
            [[package]]\r\nname = \"dup\"\r\nversion = \"2.0.0\"\r\nchecksum = \"b\"\r\n\r\n\
            [[package]]\r\nname = \"lib\"\r\nversion = \"0.1.0\"\r\ndependencies = [\r\n \"dup 2.0.0 (registry+https://x)\",\r\n]\r\n\r\n\
            [[package]]\r\nname = \"other\"\r\nversion = \"0.1.0\"\r\ndependencies = [\r\n \"dup 1.0.0\",\r\n]\r\n";
        let c = lock_closure(lock, &["app"]).unwrap();
        let names: Vec<_> = c.lines().filter_map(|l| l.strip_prefix("name = ")).collect();
        assert_eq!(names, ["\"app\"", "\"dup\"", "\"lib\""]);
        assert!(c.contains("checksum = \"b\"") && !c.contains("checksum = \"a\""));
        let edited = lock.replace("checksum = \"a\"", "checksum = \"c\"");
        assert_eq!(lock_closure(&edited, &["app"]).unwrap(), c);
        assert_ne!(lock_closure(&lock.replace("checksum = \"b\"", "checksum = \"c\""), &["app"]).unwrap(), c);
        assert!(lock_closure(lock, &["dup"]).is_err());
        assert!(lock_closure(lock, &["none"]).is_err());
    }
    // A write-once file refuses a second write and a replaced one takes it; neither leaves a candidate.
    #[test]
    fn atomic_files() {
        let root = fixture();
        let (once, replaced) = (root.join("a/once.json"), root.join("replaced.json"));
        atomic(&once, b"first", true).unwrap();
        assert!(atomic(&once, b"second", true).is_err());
        atomic(&replaced, b"first", false).unwrap();
        atomic(&replaced, b"second", false).unwrap();
        assert_eq!(fs::read(&once).unwrap(), b"first");
        assert_eq!(fs::read(&replaced).unwrap(), b"second");
        for dir in [root.join("a"), root.clone()] {
            let names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name()).collect();
            assert!(names.iter().all(|n| !n.to_string_lossy().ends_with(".candidate")), "{names:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }
    // One writer and write once runs.
    #[test]
    fn write_once_runs() {
        let out = fixture().join("run");
        let generation = Generation::new(&out, "run").unwrap();
        assert!(Generation::new(&out, "run").is_err());
        fs::write(generation.root().join("result.json"), b"accepted").unwrap();
        generation.accept_new().unwrap();
        let next = Generation::new(&out, "run").unwrap();
        assert!(next.require_new().is_err());
        assert_eq!(fs::read(out.join("result.json")).unwrap(), b"accepted");
    }
    // An unpublished failed producer keeps the previous generation.
    #[test]
    fn producer_rollback() {
        let out = fixture().join("site");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("data.js"), b"old").unwrap();
        {
            let generation = Generation::new(&out, "site").unwrap();
            fs::write(generation.root().join("data.js"), b"partial").unwrap();
        }
        assert_eq!(fs::read(out.join("data.js")).unwrap(), b"old");
    }
    // Next writer recovers an interrupted projection.
    #[test]
    fn projection_recovery() {
        let out = fixture().join("site");
        fs::create_dir_all(&out).unwrap();
        let generation = Generation::new(&out, "site").unwrap();
        let rollback = generation.stage.parent().unwrap().join("rollback");
        fs::create_dir_all(&rollback).unwrap();
        fs::write(rollback.join("data.js"), b"old").unwrap();
        fs::write(out.join("data.js"), b"partial").unwrap();
        fs::write(
            generation.store.join("pending.json"),
            serde_json::to_vec(&json!({"generation":generation.id,"files":[{"path":"data.js","existed":true}]}))
                .unwrap(),
        )
        .unwrap();
        drop(generation);
        let recovered = Generation::new(&out, "site").unwrap();
        assert_eq!(fs::read(out.join("data.js")).unwrap(), b"old");
        assert!(!recovered.store.join("pending.json").exists());
    }
}
