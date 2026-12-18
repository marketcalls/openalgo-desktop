//! Read-only access to one folder, for the conformance adapter's libraries
//! when they run in a [`ScriptRuntime`] (test support only: the adapter
//! reads a case's files and `spec/conformance.md` from an openscript
//! checkout; see `scripts/openscript-embedded/fs-shim.mjs`).

use super::limits::ScriptStop;
use super::script::ScriptRuntime;
use rquickjs::{Function, Object};
use std::path::{Component, Path, PathBuf};

impl ScriptRuntime {
    /// Install the global `openscriptFiles` (`exists`, `read`, `list`) over
    /// `root`. Paths are relative to it, and one that would leave it reads
    /// as missing.
    pub fn read_only_files(&self, root: &Path) -> Result<(), ScriptStop> {
        let root = root.to_path_buf();
        self.with(|ctx| {
            let files = Object::new(ctx.clone())?;
            let at = root.clone();
            files.set(
                "exists",
                Function::new(ctx.clone(), move |p: String| {
                    inside(&at, &p).is_some_and(|p| p.exists())
                })?,
            )?;
            let at = root.clone();
            files.set(
                "read",
                Function::new(ctx.clone(), move |p: String| {
                    inside(&at, &p).and_then(|p| std::fs::read_to_string(p).ok())
                })?,
            )?;
            let at = root.clone();
            files.set(
                "list",
                Function::new(ctx.clone(), move |p: String| {
                    inside(&at, &p).and_then(|p| listing(&p))
                })?,
            )?;
            ctx.globals().set("openscriptFiles", files)
        })
        .map_err(|e| ScriptStop::Failed(e.to_string()))
    }
}

/// `relative` under `root`, or `None` when it names anything else.
fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then(|| root.join(path))
}

/// A folder's entries, sorted, each folder with a trailing `/`.
fn listing(dir: &Path) -> Option<Vec<String>> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                name + "/"
            } else {
                name
            }
        })
        .collect();
    out.sort();
    Some(out)
}
