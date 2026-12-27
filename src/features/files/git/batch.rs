use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

use super::command;

pub(super) struct Blobs {
    root: PathBuf,
    batch: Option<Batch>,
    historical: bool,
}

impl Blobs {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            batch: None,
            historical: false,
        }
    }

    pub(super) fn historical(root: &Path) -> Self {
        Self {
            historical: true,
            ..Self::new(root)
        }
    }

    pub(super) fn read(&mut self, object: &str) -> Result<Vec<u8>> {
        let mut batch = match self.batch.take() {
            Some(batch) => batch,
            None => {
                let command = if self.historical {
                    super::historical_command(&self.root)
                } else {
                    command(&self.root)
                };
                Batch::start(&self.root, command)?
            }
        };
        let bytes = batch.read(object).context("Cannot read Git blob")?;
        self.batch = Some(batch);
        Ok(bytes)
    }
}

struct Batch {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Batch {
    fn start(root: &Path, mut command: std::process::Command) -> Result<Self> {
        let mut child = command
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .with_context(|| format!("Cannot start Git blob reader in '{}'", root.display()))?;
        let input = child.stdin.take().expect("piped Git input");
        let output = BufReader::new(child.stdout.take().expect("piped Git output"));
        Ok(Self {
            child,
            input,
            output,
        })
    }

    fn read(&mut self, object: &str) -> Result<Vec<u8>> {
        ensure!(
            matches!(object.len(), 40 | 64) && object.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid Git object ID"
        );
        writeln!(self.input, "{object}")?;
        let mut header = String::new();
        self.output.read_line(&mut header)?;
        let (id, kind, size) = super::fields(&header)?;
        ensure!(id == object && kind == "blob", "Expected a Git blob");
        let size = size.parse::<u64>().context("Invalid Git blob length")?;
        let mut bytes = Vec::new();
        self.output.by_ref().take(size).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == size, "Incomplete Git blob");
        let mut terminator = [0];
        self.output.read_exact(&mut terminator)?;
        ensure!(terminator == *b"\n", "Missing Git blob terminator");
        Ok(bytes)
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
