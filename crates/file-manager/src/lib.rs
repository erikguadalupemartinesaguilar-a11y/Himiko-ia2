//! Operaciones de archivos confinadas a una raíz (el proyecto). Ninguna ruta puede escapar de ella.
use himiko_core::{HimikoError, Result};
use std::fs;
use std::path::{Component, Path, PathBuf};

fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| HimikoError::NotFound(e.to_string()))
}

#[derive(Debug, Clone)]
pub struct Sandbox {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    pub is_dir: bool,
}

impl Sandbox {
    pub fn new(root: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            root: io(fs::canonicalize(root))?,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resuelve una ruta relativa rechazando absolutas, `..` y enlaces simbólicos que salgan de la raíz.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf> {
        let p = Path::new(rel);
        if p.is_absolute()
            || p.components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
        {
            return Err(HimikoError::Security(format!("ruta no permitida: {rel}")));
        }
        let full = self.root.join(p);
        // Comprueba el ancestro existente más cercano (por si hay un symlink fuera de la raíz).
        // `symlink_metadata` no sigue enlaces: un enlace simbólico colgante que apunte fuera de la
        // raíz cuenta como existente y su canonicalización falla (se rechaza) en vez de permitir
        // que una escritura cree el destino fuera del proyecto.
        let mut probe = full.as_path();
        while fs::symlink_metadata(probe).is_err() {
            probe = probe
                .parent()
                .ok_or_else(|| HimikoError::Security("ruta inválida".into()))?;
        }
        if !io(fs::canonicalize(probe))?.starts_with(&self.root) {
            return Err(HimikoError::Security(format!(
                "la ruta sale del proyecto: {rel}"
            )));
        }
        Ok(full)
    }

    pub fn read(&self, rel: &str) -> Result<String> {
        io(fs::read_to_string(self.resolve(rel)?))
    }

    pub fn write(&self, rel: &str, content: &str) -> Result<()> {
        self.write_bytes(rel, content.as_bytes())
    }

    /// Escribe bytes arbitrarios (binarios: `.jar`, imágenes…) con las mismas garantías de ruta.
    pub fn write_bytes(&self, rel: &str, content: &[u8]) -> Result<()> {
        let p = self.resolve(rel)?;
        if let Some(d) = p.parent() {
            io(fs::create_dir_all(d))?;
        }
        io(fs::write(p, content))
    }

    pub fn create_dir(&self, rel: &str) -> Result<()> {
        io(fs::create_dir_all(self.resolve(rel)?))
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        let dest = self.resolve(to)?;
        if let Some(d) = dest.parent() {
            io(fs::create_dir_all(d))?;
        }
        io(fs::rename(self.resolve(from)?, dest))
    }

    pub fn copy(&self, from: &str, to: &str) -> Result<()> {
        let dest = self.resolve(to)?;
        if let Some(d) = dest.parent() {
            io(fs::create_dir_all(d))?;
        }
        io(fs::copy(self.resolve(from)?, dest)).map(|_| ())
    }

    pub fn delete(&self, rel: &str) -> Result<()> {
        let p = self.resolve(rel)?;
        if p == self.root {
            return Err(HimikoError::Security(
                "no se puede borrar la raíz del proyecto".into(),
            ));
        }
        if p.is_dir() {
            io(fs::remove_dir_all(p))
        } else {
            io(fs::remove_file(p))
        }
    }

    /// Árbol ordenado; omite `.git`, `target`, `node_modules` y `.himiko`.
    pub fn tree(&self) -> Result<Vec<TreeEntry>> {
        let mut out = vec![];
        self.walk(&self.root, &mut out)?;
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn walk(&self, dir: &Path, out: &mut Vec<TreeEntry>) -> Result<()> {
        for e in io(fs::read_dir(dir))? {
            let e = io(e)?;
            let name = e.file_name().to_string_lossy().to_string();
            if matches!(
                name.as_str(),
                ".git" | "target" | "node_modules" | ".himiko"
            ) {
                continue;
            }
            let path = e.path();
            let is_dir =
                path.is_dir() && !io(fs::symlink_metadata(&path))?.file_type().is_symlink();
            let rel = path
                .strip_prefix(&self.root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push(TreeEntry { path: rel, is_dir });
            if is_dir {
                self.walk(&path, out)?;
            }
        }
        Ok(())
    }

    pub fn search_name(&self, needle: &str) -> Result<Vec<String>> {
        let n = needle.to_lowercase();
        Ok(self
            .tree()?
            .into_iter()
            .filter(|e| e.path.to_lowercase().contains(&n))
            .map(|e| e.path)
            .collect())
    }

    /// Busca texto dentro de archivos legibles como UTF-8. Devuelve (ruta, nº de línea, línea).
    pub fn search_content(&self, needle: &str) -> Result<Vec<(String, usize, String)>> {
        let mut hits = vec![];
        for e in self.tree()?.into_iter().filter(|e| !e.is_dir) {
            if let Ok(text) = fs::read_to_string(self.root.join(&e.path)) {
                for (i, line) in text.lines().enumerate() {
                    if line.contains(needle) {
                        hits.push((e.path.clone(), i + 1, line.to_string()));
                    }
                }
            }
        }
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sb() -> (tempfile::TempDir, Sandbox) {
        let d = tempfile::tempdir().unwrap();
        let s = Sandbox::new(d.path()).unwrap();
        (d, s)
    }

    #[test]
    fn rejects_escape_attempts() {
        let (_d, s) = sb();
        assert!(s.resolve("../x").is_err());
        assert!(s.resolve("/etc/passwd").is_err());
        assert!(s.resolve("a/../../x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let (d, s) = sb();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        assert!(s.write("link/evil.txt", "x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_write_through_dangling_symlink() {
        let (d, s) = sb();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("no_existe.txt");
        std::os::unix::fs::symlink(&target, d.path().join("colgante")).unwrap();
        assert!(s.write("colgante", "x").is_err());
        assert!(!target.exists());
    }

    #[test]
    fn crud_and_tree() {
        let (_d, s) = sb();
        s.write("src/main.rs", "fn main() {}\n// hola").unwrap();
        s.copy("src/main.rs", "src/b.rs").unwrap();
        s.rename("src/b.rs", "lib/c.rs").unwrap();
        let paths: Vec<_> = s.tree().unwrap().into_iter().map(|e| e.path).collect();
        assert!(paths.contains(&"lib/c.rs".to_string()) && paths.contains(&"src".to_string()));
        s.delete("lib").unwrap();
        assert!(s.read("lib/c.rs").is_err());
    }

    #[test]
    fn searches() {
        let (_d, s) = sb();
        s.write("a/notes.txt", "uno\nhola mundo").unwrap();
        assert_eq!(s.search_name("NOTES").unwrap(), vec!["a/notes.txt"]);
        assert_eq!(s.search_content("hola").unwrap()[0].1, 2);
    }

    #[test]
    fn cannot_delete_root() {
        let (_d, s) = sb();
        assert!(s.delete("").is_err());
    }
}
