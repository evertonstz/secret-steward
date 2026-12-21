//! What the helper itself finds out about where a command runs, instead of trusting what the caller says (D5, D6).
//!
//! `--root` and `--main` are the caller's claims. The folder is real (`current_dir`). The helper reads the main
//! worktree of the repository from the files git keeps, with no subprocess, and refuses a claim that differs.
//!
//! Ours: `gix-discover` 0.58 finds the same folders, but believes a `.git` file that names somebody else's worktree and
//! calls a submodule a linked worktree, so every check here would stay. It brings 51 crates (tried 2026-12-21).

use std::{
    fs,
    path::{Path, PathBuf},
};

use steward_core::{Fail, model::Workspace, policy::covers};

/// The folder of the repository's first worktree, as git records it, for a command in `folder`.
///
/// A `.git` folder: this is the main worktree. A `.git` file: it names the worktree's own git directory, whose
/// `commondir` leads to the shared one. A worktree that does not point back to that `.git` file is not believed:
/// anybody can write a `.git` file that names another repository.
pub fn main_root_of(folder: &Path) -> Option<PathBuf> {
    for dir in folder.ancestors() {
        let dot_git = dir.join(".git");
        let Ok(meta) = fs::symlink_metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() {
            return Some(dir.to_path_buf());
        }
        if !meta.is_file() {
            return None;
        }
        return linked_main(dir, &dot_git);
    }
    None
}

fn linked_main(dir: &Path, dot_git: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dot_git).ok()?;
    let named = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let gitdir = dir.join(named).canonicalize().ok()?;
    let Ok(common) = fs::read_to_string(gitdir.join("commondir")) else {
        // A submodule's git directory has no `commondir`: its folder is the root of its own repository.
        return gitdir.is_dir().then(|| dir.to_path_buf());
    };
    let common = gitdir.join(common.trim()).canonicalize().ok()?;
    let back = fs::read_to_string(gitdir.join("gitdir")).ok()?;
    let theirs = Path::new(back.trim()).canonicalize().ok()?;
    if theirs != dot_git.canonicalize().ok()? || common.file_name()? != ".git" {
        return None;
    }
    Some(common.parent()?.to_path_buf())
}

fn same(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (Path::new(a).canonicalize(), Path::new(b).canonicalize()),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The workspace the command really has: the caller's `root`, and a `main_root` the helper found itself. A `main_root`
/// the caller names that is not the one found is refused.
pub fn checked(claimed: Workspace, folder: &str) -> Result<Workspace, Fail> {
    let found = main_root_of(Path::new(folder)).and_then(|p| p.to_str().map(str::to_owned));
    let main_root = match (claimed.main_root, found) {
        (None, found) => found,
        (Some(said), Some(found)) if same(&said, &found) => Some(said),
        _ => {
            return Err(Fail::invalid(
                "The repository the command names is not the one it runs in.",
            ));
        }
    };
    Ok(Workspace {
        root: claimed.root,
        main_root,
    })
}

/// The folder as spelled under `root`, when both name the same place through a link (`/tmp` for `/private/tmp`).
/// Anything else is returned as it is, for the core to refuse.
pub fn within(root: &str, folder: &str) -> String {
    if covers(root, folder) {
        return folder.to_owned();
    }
    let (Ok(r), Ok(f)) = (
        Path::new(root).canonicalize(),
        Path::new(folder).canonicalize(),
    ) else {
        return folder.to_owned();
    };
    match f.strip_prefix(&r) {
        Ok(rest) => Path::new(root).join(rest).to_string_lossy().into_owned(),
        Err(_) => folder.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn dirs(names: &[&str]) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        for n in names {
            fs::create_dir_all(t.path().join(n)).unwrap();
        }
        t
    }

    /// A repository with one linked worktree, laid out the way `git worktree add` does.
    fn repo_with_worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = dirs(&["main/.git/worktrees/w", "w/src"]);
        let root = t.path().canonicalize().unwrap();
        let (main, work) = (root.join("main"), root.join("w"));
        fs::write(
            work.join(".git"),
            format!("gitdir: {}\n", main.join(".git/worktrees/w").display()),
        )
        .unwrap();
        let admin = main.join(".git/worktrees/w");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", work.join(".git").display()),
        )
        .unwrap();
        (t, main, work)
    }

    #[test]
    fn a_plain_repository_is_its_own_main() {
        let t = dirs(&["r/.git", "r/a/b"]);
        let r = t.path().canonicalize().unwrap().join("r");
        assert_eq!(main_root_of(&r.join("a/b")), Some(r.clone()));
        assert_eq!(main_root_of(&r), Some(r));
        assert_eq!(main_root_of(&dirs(&["x"]).path().join("x")), None);
    }

    #[test]
    fn a_linked_worktree_leads_to_the_main_one() {
        let (_t, main, work) = repo_with_worktree();
        assert_eq!(main_root_of(&work), Some(main.clone()));
        assert_eq!(main_root_of(&work.join("src")), Some(main));
    }

    #[test]
    fn a_git_file_that_names_somebody_elses_repository_is_not_believed() {
        let (t, main, _) = repo_with_worktree();
        let evil = t.path().canonicalize().unwrap().join("evil");
        fs::create_dir_all(&evil).unwrap();
        fs::write(
            evil.join(".git"),
            format!("gitdir: {}\n", main.join(".git/worktrees/w").display()),
        )
        .unwrap();
        assert_eq!(
            main_root_of(&evil),
            None,
            "the worktree does not point back"
        );
    }

    #[test]
    fn a_submodule_is_its_own_main() {
        let t = dirs(&["super/.git/modules/s", "super/s"]);
        let root = t.path().canonicalize().unwrap().join("super");
        fs::write(root.join("s/.git"), "gitdir: ../.git/modules/s\n").unwrap();
        assert_eq!(main_root_of(&root.join("s")), Some(root.join("s")));
    }

    #[test]
    fn a_claimed_main_must_be_the_one_found() {
        let (_t, main, work) = repo_with_worktree();
        let (m, w) = (main.to_str().unwrap(), work.to_str().unwrap());
        let claim = |main_root: Option<&str>| {
            checked(
                Workspace {
                    root: w.into(),
                    main_root: main_root.map(Into::into),
                },
                w,
            )
        };
        assert_eq!(claim(Some(m)).unwrap().main_root.as_deref(), Some(m));
        assert_eq!(
            claim(None).unwrap().main_root.as_deref(),
            Some(m),
            "found, not claimed"
        );
        for lie in ["/somewhere/else", w] {
            assert_eq!(
                claim(Some(lie)).unwrap_err().code,
                steward_core::Code::Invalid
            );
        }
        let none = dirs(&["x"]);
        let x = none.path().join("x");
        let x = x.to_str().unwrap();
        let claim = |m: Option<&str>| {
            checked(
                Workspace {
                    root: x.into(),
                    main_root: m.map(Into::into),
                },
                x,
            )
        };
        assert_eq!(claim(None).unwrap().main_root, None);
        assert!(claim(Some(m)).is_err(), "a repository that is not there");
    }

    #[test]
    fn a_folder_is_spelled_under_its_root_through_a_link() {
        let t = dirs(&["real/sub"]);
        let real = t.path().canonicalize().unwrap().join("real");
        let link = t.path().canonicalize().unwrap().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (link_s, sub) = (link.to_str().unwrap(), real.join("sub"));
        assert_eq!(
            within(link_s, sub.to_str().unwrap()),
            format!("{link_s}/sub")
        );
        assert_eq!(within("/a", "/a/b"), "/a/b");
        assert_eq!(within("/a", "/elsewhere"), "/elsewhere");
        assert_eq!(within(link_s, "/usr"), "/usr");
    }
}
