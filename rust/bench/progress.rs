//! Durable run manifest and per-case checkpoints.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::Case;

pub(super) const VERSION: &str = "deslop-benchmark-v1";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Manifest {
    version: String,
    pub args: Value,
    pub meta: Value,
    pub cases: Vec<Enrollment>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Enrollment {
    pub id: String,
    genre: String,
    expect: String,
    input_sha256: String,
}

impl Manifest {
    pub fn new(args: Value, meta: Value, cases: &[Case]) -> Self {
        Self {
            version: VERSION.into(),
            args,
            meta,
            cases: cases
                .iter()
                .map(|case| Enrollment {
                    id: case.id.clone(),
                    genre: case.genre.clone(),
                    expect: case.expect.clone(),
                    input_sha256: crate::battery::text_hash(&case.text),
                })
                .collect(),
        }
    }

    pub fn load(root: &Path) -> io::Result<Self> {
        let manifest: Self = read(&root.join("manifest.json"))?;
        if manifest.version != VERSION
            || manifest.cases.is_empty()
            || manifest
                .cases
                .iter()
                .map(|case| &case.id)
                .collect::<BTreeSet<_>>()
                .len()
                != manifest.cases.len()
            || manifest.cases.iter().any(|case| {
                case.id.is_empty()
                    || !case
                        .id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported or invalid benchmark manifest",
            ));
        }
        Ok(manifest)
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        save_json(&root.join("manifest.json"), self)
    }
}

pub(super) fn lock(root: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".lock"))?;
    file.try_lock()
        .map_err(|error| io::Error::other(format!("Cannot lock the benchmark run: {error}")))?;
    Ok(file)
}

pub(crate) fn run_active(root: &Path) -> io::Result<bool> {
    let file = match File::open(root.join(".lock")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {error}", path.display()),
        )
    })
}

fn save_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    save(path, &bytes)
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().expect("benchmark file parent");
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    File::open(dir)?.sync_all()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Progress {
    edit: Stage,
    pub holdout: BTreeMap<String, Stage>,
}

impl Progress {
    pub fn load(path: &Path) -> io::Result<Self> {
        match read(&path.join("progress.json")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            result => result,
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        save_json(&path.join("progress.json"), self)
    }

    pub fn edit(&self) -> &Stage {
        &self.edit
    }

    pub fn begin_edit(&mut self, path: &Path) -> io::Result<PathBuf> {
        let attempt = self.edit.begin();
        if attempt == 1 {
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
                Err(error) => return Err(error),
            }
            File::open(path.parent().expect("benchmark root"))?.sync_all()?;
        }
        self.save(path)?;
        Ok(edit_dir(path, attempt))
    }

    pub fn finish_edit(&mut self, path: &Path, row: Value) -> io::Result<()> {
        self.edit.finish(row);
        self.save(path)
    }

    pub fn edit_dir(&self, path: &Path) -> PathBuf {
        edit_dir(path, self.edit.attempts.len())
    }

    fn unrecorded_edit_dirs(&self, path: &Path) -> Vec<PathBuf> {
        self.edit
            .attempts
            .iter()
            .enumerate()
            .filter_map(|(index, attempt)| {
                (!matches!(attempt, Attempt::Recorded(_))).then(|| edit_dir(path, index + 1))
            })
            .collect()
    }

    pub fn row(&self, case: &Enrollment) -> Value {
        let mut row =
            self.edit.result().cloned().unwrap_or_else(
                || json!({"id": case.id, "genre": case.genre, "expect": case.expect}),
            );
        row["arm"] = json!("editor");
        row["edit_status"] = json!(self.edit.status());
        row["edit_attempts"] = json!(self.edit.attempts.len());
        row["uncertain_edit_attempts"] = json!(self.edit.uncertain_attempts());
        row
    }
}

fn edit_dir(path: &Path, attempt: usize) -> PathBuf {
    if attempt <= 1 {
        path.to_owned()
    } else {
        path.join(format!("edit-attempt-{attempt}"))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Stage {
    attempts: Vec<Attempt>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "result")]
enum Attempt {
    Running,
    Uncertain,
    Recorded(Value),
}

impl Stage {
    pub fn begin(&mut self) -> usize {
        if let Some(attempt @ Attempt::Running) = self.attempts.last_mut() {
            *attempt = Attempt::Uncertain;
        }
        self.attempts.push(Attempt::Running);
        self.attempts.len()
    }

    pub fn finish(&mut self, result: Value) {
        *self.attempts.last_mut().expect("active benchmark stage") = Attempt::Recorded(result);
    }

    pub fn result(&self) -> Option<&Value> {
        match self.attempts.last() {
            Some(Attempt::Recorded(value)) => Some(value),
            _ => None,
        }
    }

    pub fn status(&self) -> &'static str {
        match self.attempts.last() {
            None => "pending",
            Some(Attempt::Recorded(_)) => "recorded",
            _ => "uncertain",
        }
    }

    pub fn uncertain_attempts(&self) -> usize {
        self.attempts
            .iter()
            .filter(|attempt| matches!(attempt, Attempt::Running | Attempt::Uncertain))
            .count()
    }
}

pub(crate) fn observed_rows(root: &Path) -> io::Result<Vec<(String, PathBuf, Value)>> {
    let manifest = Manifest::load(root)?;
    manifest
        .cases
        .iter()
        .map(|case| {
            let path = root.join(&case.id);
            let progress = Progress::load(&path)?;
            let mut row = progress.row(case);
            super::add_interrupted_usage(&mut row, &progress.unrecorded_edit_dirs(&path))?;
            super::holdout::apply(&mut row, &progress, &manifest.meta["holdout_plan"]);
            Ok((case.id.clone(), progress.edit_dir(&path), row))
        })
        .collect()
}

pub(super) fn write_results(path: &Path, meta: &Value, rows: &[Value]) -> io::Result<()> {
    let document = json!({"version": VERSION, "meta": meta, "rows":rows});
    save_json(&path.join("results.json"), &document)
}
