//! Git local con libgit2 (`Repo`) y Git remoto por HTTPS sin binario externo (`remote`).
pub mod remote;

use git2::{BranchType, Repository, Signature, StatusOptions};
use himiko_core::{HimikoError, Result};
use std::path::Path;

fn g<T>(r: std::result::Result<T, git2::Error>) -> Result<T> {
    r.map_err(|e| HimikoError::NotFound(e.message().to_string()))
}

pub struct Repo(Repository);

impl Repo {
    pub fn init(path: &Path) -> Result<Self> {
        Ok(Self(g(Repository::init(path))?))
    }
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self(g(Repository::open(path))?))
    }

    pub fn add_all(&self) -> Result<()> {
        let mut idx = g(self.0.index())?;
        g(idx.add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None))?;
        g(idx.write())
    }

    pub fn commit(&self, message: &str, author: &str, email: &str) -> Result<String> {
        let sig = g(Signature::now(author, email))?;
        let mut idx = g(self.0.index())?;
        let tree = g(self.0.find_tree(g(idx.write_tree())?))?;
        let parent = self.0.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        Ok(g(self
            .0
            .commit(Some("HEAD"), &sig, &sig, message, &tree, &parents))?
        .to_string())
    }

    pub fn status(&self) -> Result<Vec<(String, String)>> {
        let mut o = StatusOptions::new();
        o.include_untracked(true);
        let st = g(self.0.statuses(Some(&mut o)))?;
        Ok(st
            .iter()
            .map(|e| {
                (
                    e.path().unwrap_or("").to_string(),
                    format!("{:?}", e.status()),
                )
            })
            .collect())
    }

    pub fn log(&self, max: usize) -> Result<Vec<(String, String)>> {
        let mut w = g(self.0.revwalk())?;
        if g(w.push_head()).is_err() {
            return Ok(vec![]);
        }
        w.take(max)
            .map(|id| {
                let c = g(self.0.find_commit(g(id)?))?;
                Ok((c.id().to_string(), c.summary().unwrap_or("").to_string()))
            })
            .collect()
    }

    pub fn create_branch(&self, name: &str) -> Result<()> {
        let head = g(g(self.0.head())?.peel_to_commit())?;
        g(self.0.branch(name, &head, false)).map(|_| ())
    }

    pub fn branches(&self) -> Result<Vec<String>> {
        let mut out = vec![];
        for b in g(self.0.branches(Some(BranchType::Local)))? {
            if let Some(n) = g(g(b)?.0.name())? {
                out.push(n.to_string());
            }
        }
        Ok(out)
    }

    /// Cambia de rama; con cambios locales sin confirmar falla en vez de sobrescribirlos.
    pub fn checkout(&self, branch: &str) -> Result<()> {
        let obj = g(self.0.revparse_single(&format!("refs/heads/{branch}")))?;
        g(self
            .0
            .checkout_tree(&obj, Some(git2::build::CheckoutBuilder::new().safe())))?;
        g(self.0.set_head(&format!("refs/heads/{branch}")))
    }

    pub fn diff_workdir(&self) -> Result<String> {
        let head = g(g(self.0.head())?.peel_to_tree())?;
        let d = g(self.0.diff_tree_to_workdir_with_index(Some(&head), None))?;
        let mut out = String::new();
        g(d.print(git2::DiffFormat::Patch, |_, _, l| {
            if matches!(l.origin(), '+' | '-' | ' ') {
                out.push(l.origin());
            }
            out.push_str(&String::from_utf8_lossy(l.content()));
            true
        }))?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> (tempfile::TempDir, Repo) {
        let d = tempfile::tempdir().unwrap();
        let r = Repo::init(d.path()).unwrap();
        (d, r)
    }
    fn commit(d: &tempfile::TempDir, r: &Repo, file: &str, c: &str, msg: &str) {
        fs::write(d.path().join(file), c).unwrap();
        r.add_all().unwrap();
        r.commit(msg, "t", "t@t.t").unwrap();
    }

    #[test]
    fn commit_and_log() {
        let (d, r) = repo();
        commit(&d, &r, "a.txt", "1", "primero");
        commit(&d, &r, "a.txt", "2", "segundo");
        let l = r.log(10).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].1, "segundo");
    }

    #[test]
    fn status_and_diff() {
        let (d, r) = repo();
        commit(&d, &r, "a.txt", "uno\n", "c1");
        fs::write(d.path().join("a.txt"), "dos\n").unwrap();
        assert!(r.status().unwrap().iter().any(|(p, _)| p == "a.txt"));
        let diff = r.diff_workdir().unwrap();
        assert!(diff.contains("-uno") && diff.contains("+dos"));
    }

    #[test]
    fn branches_and_safe_checkout() {
        let (d, r) = repo();
        commit(&d, &r, "a.txt", "uno\n", "c1");
        r.create_branch("feat").unwrap();
        assert!(r.branches().unwrap().contains(&"feat".to_string()));
        r.checkout("feat").unwrap();
        commit(&d, &r, "a.txt", "feat\n", "c2");
        let main = r
            .branches()
            .unwrap()
            .into_iter()
            .find(|b| b != "feat")
            .unwrap();
        fs::write(d.path().join("a.txt"), "sucio\n").unwrap(); // cambio local sin confirmar
        assert!(
            r.checkout(&main).is_err(),
            "no debe sobrescribir cambios locales"
        );
        assert_eq!(
            fs::read_to_string(d.path().join("a.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "sucio\n"
        );
    }
}
