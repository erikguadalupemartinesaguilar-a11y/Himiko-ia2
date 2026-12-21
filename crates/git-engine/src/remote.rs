//! Git remoto por HTTPS con libgit2: no depende de ningún binario externo (no existe en Android).
//! El token viaja en memoria por callbacks de credenciales; nunca en URL, configuración ni logs.
use git2::{Cred, CredentialType, FetchOptions, PushOptions, RemoteCallbacks, Repository};
use himiko_core::{HimikoError, Result};
use std::path::Path;

fn g<T>(r: std::result::Result<T, git2::Error>) -> Result<T> {
    r.map_err(|e| HimikoError::Invalid(format!("git remoto: {}", e.message())))
}

/// El token solo puede viajar hacia GitHub por HTTPS: un `origin` ajeno (p. ej. traído en un
/// proyecto importado) o una redirección no deben poder recibirlo.
fn token_allowed_for(url: &str) -> bool {
    url.starts_with("https://github.com/")
}

fn callbacks<'a>(token: &'a str) -> RemoteCallbacks<'a> {
    let mut cb = RemoteCallbacks::new();
    let mut attempts = 0u8;
    cb.credentials(move |url, _user, allowed| {
        if !token_allowed_for(url) {
            return Err(git2::Error::from_str(
                "el token solo se envía a https://github.com",
            ));
        }
        // libgit2 reintenta la autenticación indefinidamente si se rechaza: solo se ofrece una vez.
        attempts += 1;
        if attempts > 1 {
            return Err(git2::Error::from_str(
                "GitHub rechazó el token: vuelve a iniciar sesión",
            ));
        }
        if allowed.contains(CredentialType::USER_PASS_PLAINTEXT) {
            Cred::userpass_plaintext("x-access-token", token)
        } else {
            Err(git2::Error::from_str(
                "el servidor no acepta token por HTTPS",
            ))
        }
    });
    cb
}

/// Registra `origin` apuntando a `url` si aún no existe (equivale a `git remote add origin`).
pub fn ensure_origin(dir: &Path, url: &str) -> Result<()> {
    let repo = g(Repository::open(dir))?;
    if repo.find_remote("origin").is_ok() {
        return Ok(());
    }
    g(repo.remote("origin", url)).map(|_| ())
}

/// Clona `url` en `dest` (clon completo: los superficiales impedirían el push posterior).
pub fn clone(url: &str, dest: &Path, token: &str) -> Result<()> {
    let mut fo = FetchOptions::new();
    fo.remote_callbacks(callbacks(token));
    let mut builder = git2::build::RepoBuilder::new();
    builder.fetch_options(fo);
    g(builder.clone(url, dest)).map(|_| ())
}

/// Empuja la rama actual hacia `branch` en `origin` (equivale a `git push origin HEAD:refs/heads/branch`).
pub fn push(dir: &Path, branch: &str, token: &str) -> Result<String> {
    let repo = g(Repository::open(dir))?;
    let head = g(repo.head())?;
    let local = head
        .shorthand()
        .ok_or_else(|| HimikoError::Invalid("HEAD no apunta a una rama".into()))?
        .to_string();
    let refspec = format!("refs/heads/{local}:refs/heads/{branch}");
    let mut remote = g(repo.find_remote("origin"))?;
    let mut opts = PushOptions::new();
    opts.remote_callbacks(callbacks(token));
    g(remote.push(&[refspec.as_str()], Some(&mut opts)))?;
    Ok(format!("push {refspec} → origin: ok"))
}

/// Trae `branch` de `origin` y avanza rápido (equivale a `git pull --ff-only origin branch`).
/// Nunca fusiona ni sobrescribe cambios sin confirmar: el checkout seguro de libgit2 lo impide.
pub fn pull_ff_only(dir: &Path, branch: &str, token: &str) -> Result<String> {
    let repo = g(Repository::open(dir))?;
    let current = g(repo.head())?
        .shorthand()
        .ok_or_else(|| HimikoError::Invalid("HEAD no apunta a una rama".into()))?
        .to_string();
    if current != branch {
        return Err(HimikoError::Invalid(format!(
            "estás en «{current}»: cambia a «{branch}» antes de actualizar"
        )));
    }
    let mut remote = g(repo.find_remote("origin"))?;
    let mut fo = FetchOptions::new();
    fo.remote_callbacks(callbacks(token));
    let refspec = format!("refs/heads/{branch}:refs/remotes/origin/{branch}");
    g(remote.fetch(&[refspec.as_str()], Some(&mut fo), None))?;
    let origin_ref = format!("refs/remotes/origin/{branch}");
    let origin_commit = g(g(repo.find_reference(&origin_ref))?.peel_to_commit())?;
    let annotated = g(repo.find_annotated_commit(origin_commit.id()))?;
    let (analysis, _) = g(repo.merge_analysis(&[&annotated]))?;
    if analysis.is_up_to_date() {
        return Ok(format!("pull origin/{branch}: ya estaba al día"));
    }
    if !analysis.is_fast_forward() {
        return Err(HimikoError::Invalid(format!(
            "«{branch}» divergió de origin/{branch}: solo se permite avance rápido; confirma o desecha tus cambios y vuelve a intentarlo"
        )));
    }
    let obj = g(repo.find_object(origin_commit.id(), Some(git2::ObjectType::Commit)))?;
    g(repo.checkout_tree(&obj, Some(git2::build::CheckoutBuilder::new().safe())))?;
    g(repo.reference(
        &format!("refs/heads/{branch}"),
        origin_commit.id(),
        true,
        "pull --ff-only",
    ))?;
    Ok(format!(
        "pull origin/{branch}: avance rápido a {}",
        &origin_commit.id().to_string()[..7]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Lee un archivo normalizando `\r\n` → `\n`: en Windows `core.autocrlf` puede convertir el fin de línea.
    fn read_norm(p: impl AsRef<Path>) -> String {
        fs::read_to_string(p).unwrap().replace("\r\n", "\n")
    }

    #[test]
    fn token_only_goes_to_github_https() {
        assert!(token_allowed_for("https://github.com/o/r.git"));
        for bad in [
            "http://github.com/o/r.git",
            "https://github.com.evil.example/o/r.git",
            "https://evil.example/github.com/o/r.git",
            "git@github.com:o/r.git",
            "file:///tmp/r",
        ] {
            assert!(!token_allowed_for(bad), "{bad}");
        }
    }

    fn commit_all(repo: &Repository, msg: &str) -> git2::Oid {
        let sig = git2::Signature::now("t", "t@t.t").unwrap();
        let mut idx = repo.index().unwrap();
        idx.add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        idx.write().unwrap();
        let tree = repo.find_tree(idx.write_tree().unwrap()).unwrap();
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, msg, &tree, &parents)
            .unwrap()
    }

    fn head_branch(repo: &Repository) -> String {
        repo.head().unwrap().shorthand().unwrap().to_string()
    }

    /// Clone + pull reales sobre el transporte local de libgit2 (sin red y sin mocks).
    #[test]
    fn clone_y_pull_sobre_transporte_local() {
        let base = tempfile::tempdir().unwrap();
        let origin_dir = base.path().join("origin");
        let origin = Repository::init(&origin_dir).unwrap();
        fs::write(origin_dir.join("a.txt"), "uno\n").unwrap();
        commit_all(&origin, "c1");

        let work_dir = base.path().join("work");
        clone(origin_dir.to_str().unwrap(), &work_dir, "").unwrap();
        assert_eq!(read_norm(work_dir.join("a.txt")), "uno\n");

        fs::write(origin_dir.join("a.txt"), "dos\n").unwrap();
        commit_all(&origin, "c2");
        ensure_origin(&work_dir, origin_dir.to_str().unwrap()).unwrap();
        let br = head_branch(&Repository::open(&work_dir).unwrap());
        pull_ff_only(&work_dir, &br, "").unwrap();
        assert_eq!(read_norm(work_dir.join("a.txt")), "dos\n");
    }

    /// Push real sobre el transporte local: lo empujado aparece en un clon nuevo.
    #[test]
    fn push_sobre_transporte_local_publica_en_origin() {
        let base = tempfile::tempdir().unwrap();
        let origin_dir = base.path().join("origin.git");
        Repository::init_bare(&origin_dir).unwrap();

        let seed_dir = base.path().join("seed");
        let seed = Repository::init(&seed_dir).unwrap();
        fs::write(seed_dir.join("a.txt"), "uno\n").unwrap();
        commit_all(&seed, "c1");
        ensure_origin(&seed_dir, origin_dir.to_str().unwrap()).unwrap();
        let seed_br = head_branch(&seed);
        push(&seed_dir, &seed_br, "").unwrap();

        let work_dir = base.path().join("work");
        clone(origin_dir.to_str().unwrap(), &work_dir, "").unwrap();
        assert_eq!(read_norm(work_dir.join("a.txt")), "uno\n");

        fs::write(work_dir.join("b.txt"), "nuevo\n").unwrap();
        let work = Repository::open(&work_dir).unwrap();
        let work_br = head_branch(&work);
        commit_all(&work, "c2");
        ensure_origin(&work_dir, origin_dir.to_str().unwrap()).unwrap();
        push(&work_dir, &work_br, "").unwrap();

        let third_dir = base.path().join("third");
        clone(origin_dir.to_str().unwrap(), &third_dir, "").unwrap();
        assert_eq!(read_norm(third_dir.join("b.txt")), "nuevo\n");
    }

    /// El pull solo avanza rápido: historiales divergentes se rechazan sin tocar nada.
    #[test]
    fn pull_rechaza_historiales_divergentes() {
        let base = tempfile::tempdir().unwrap();
        let origin_dir = base.path().join("origin.git");
        Repository::init_bare(&origin_dir).unwrap();

        let seed_dir = base.path().join("seed");
        let seed = Repository::init(&seed_dir).unwrap();
        fs::write(seed_dir.join("a.txt"), "uno\n").unwrap();
        commit_all(&seed, "c1");
        ensure_origin(&seed_dir, origin_dir.to_str().unwrap()).unwrap();
        let seed_br = head_branch(&seed);
        push(&seed_dir, &seed_br, "").unwrap();

        let work_dir = base.path().join("work");
        clone(origin_dir.to_str().unwrap(), &work_dir, "").unwrap();
        let work = Repository::open(&work_dir).unwrap();
        let work_br = head_branch(&work);
        fs::write(work_dir.join("local.txt"), "local\n").unwrap();
        commit_all(&work, "local");

        // origin avanza mientras el clon diverge por su camino
        fs::write(seed_dir.join("s.txt"), "remoto\n").unwrap();
        commit_all(&seed, "remoto");
        push(&seed_dir, &seed_br, "").unwrap();

        assert!(pull_ff_only(&work_dir, &work_br, "").is_err());
        // nada se sobrescribió
        assert!(work_dir.join("local.txt").exists());
        assert!(!work_dir.join("s.txt").exists());
    }

    /// Clon real por HTTPS desde GitHub (repositorio público de ejemplo). Necesita red, por eso va
    /// ignorada en `cargo test`; se ejecuta con `cargo test -p git-engine -- --ignored`.
    #[test]
    #[ignore = "requiere acceso a Internet"]
    fn clone_https_real_desde_github() {
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("hello");
        clone("https://github.com/octocat/Hello-World.git", &dest, "").expect("clon HTTPS");
        assert!(dest.join("README").exists());
    }
}
