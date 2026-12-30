use git2::{DiffFormat, DiffOptions, Repository, Status, StatusOptions};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub fn changed(root: &Path) -> BTreeMap<PathBuf, u32> {
    let Ok(repo) = Repository::discover(root) else {
        return BTreeMap::new();
    };
    let Some(base) = repo.workdir() else {
        return BTreeMap::new();
    };
    let mut options = StatusOptions::new();
    options.include_untracked(true).recurse_untracked_dirs(true);
    let Ok(statuses) = repo.statuses(Some(&mut options)) else {
        return BTreeMap::new();
    };
    statuses
        .iter()
        .filter_map(|s| {
            let status = s.status();
            let color = if status.intersects(Status::WT_DELETED | Status::INDEX_DELETED) {
                0xE5646E
            } else if status.intersects(Status::WT_NEW | Status::INDEX_NEW) {
                0x7FBF7F
            } else {
                0xE09A52
            };
            Some((base.join(s.path().ok()?), color))
        })
        .collect()
}

pub fn diff(root: &Path, file: &str) -> Result<String, git2::Error> {
    let repo = Repository::discover(root)?;
    let head = repo.head().and_then(|h| h.peel_to_tree()).ok();
    let mut options = DiffOptions::new();
    options
        .pathspec(file)?
        .disable_pathspec_match(true)
        .include_untracked(true)
        .show_untracked_content(true);
    let diff = repo.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options))?;
    let mut out = String::new();
    diff.print(DiffFormat::Patch, |_, _, line| {
        if matches!(line.origin(), '+' | '-' | ' ') {
            out.push(line.origin());
        }
        out.push_str(&String::from_utf8_lossy(line.content()));
        true
    })?;
    Ok(out)
}

pub fn branch(root: &Path) -> String {
    let Ok(repo) = Repository::discover(root) else {
        return String::new();
    };
    let Ok(head) = repo.head() else {
        return String::new();
    };
    head.shorthand()
        .map(|name| format!("⎇ {name}"))
        .unwrap_or_default()
}

pub type Pair = (Option<(u32, String)>, Option<(u32, String)>);

pub fn side_by_side(root: &Path, file: &str) -> Result<Vec<Pair>, git2::Error> {
    let repo = Repository::discover(root)?;
    let head = repo.head().and_then(|h| h.peel_to_tree()).ok();
    let mut options = DiffOptions::new();
    options
        .pathspec(file)?
        .disable_pathspec_match(true)
        .include_untracked(true)
        .show_untracked_content(true)
        .context_lines(1_000_000);
    let diff = repo.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options))?;
    let mut rows: Vec<Pair> = Vec::new();
    // Removed lines wait here to be paired with the added lines that follow them.
    let mut open = 0;
    diff.foreach(
        &mut |_, _| true,
        None,
        None,
        Some(&mut |_, _, line| {
            let text = String::from_utf8_lossy(line.content())
                .trim_end()
                .replace('\t', "    ");
            match line.origin() {
                '-' => rows.push((line.old_lineno().map(|n| (n, text)), None)),
                '+' => {
                    let new = line.new_lineno().map(|n| (n, text));
                    match rows[open..].iter_mut().find(|r| r.1.is_none()) {
                        Some(row) => row.1 = new,
                        None => rows.push((None, new)),
                    }
                }
                ' ' => {
                    rows.push((
                        line.old_lineno().map(|n| (n, text.clone())),
                        line.new_lineno().map(|n| (n, text)),
                    ));
                    open = rows.len();
                }
                _ => {}
            }
            true
        }),
    )?;
    Ok(rows)
}
