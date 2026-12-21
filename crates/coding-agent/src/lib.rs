//! Modificaciones controladas: mostrar diff -> punto de restauración -> aprobación -> aplicar -> deshacer.
//! La IA solo PROPONE un `ChangeSet`; nada se escribe sin `approved = true`, y borrar exige permiso aparte.
use file_manager::Sandbox;
use himiko_core::{HimikoError, Result};
use similar::TextDiff;

#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: String,
    /// `None` = eliminar el archivo.
    pub new_content: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ChangeSet {
    pub changes: Vec<FileChange>,
}

#[derive(Debug, Clone)]
pub struct Approval {
    pub approved: bool,
    pub allow_delete: bool,
}

pub fn preview_diff(sb: &Sandbox, cs: &ChangeSet) -> Result<String> {
    let mut out = String::new();
    for c in &cs.changes {
        let old = sb.read(&c.path).unwrap_or_default();
        let new = c.new_content.clone().unwrap_or_default();
        out.push_str(
            &TextDiff::from_lines(&old, &new)
                .unified_diff()
                .header(&format!("a/{}", c.path), &format!("b/{}", c.path))
                .to_string(),
        );
    }
    Ok(out)
}

pub fn affected_files(cs: &ChangeSet) -> Vec<String> {
    cs.changes.iter().map(|c| c.path.clone()).collect()
}

/// Aplica el conjunto y devuelve el id del punto de restauración creado antes de tocar nada.
pub fn apply(
    sb: &Sandbox,
    cs: &ChangeSet,
    approval: &Approval,
    restore_id: &str,
) -> Result<String> {
    if !approval.approved {
        return Err(HimikoError::Security(
            "cambios sin aprobación del usuario".into(),
        ));
    }
    if cs.changes.iter().any(|c| c.new_content.is_none()) && !approval.allow_delete {
        return Err(HimikoError::Security(
            "el agente no tiene permiso para eliminar archivos".into(),
        ));
    }
    for c in &cs.changes {
        sb.resolve(&c.path)?;
    } // valida todas las rutas antes de escribir
    let id = project_manager::create_restore_point(sb, restore_id, &affected_files(cs))?;
    for c in &cs.changes {
        match &c.new_content {
            Some(t) => sb.write(&c.path, t)?,
            None => sb.delete(&c.path)?,
        }
    }
    Ok(id)
}

/// Deshace un `apply`: restaura contenidos y elimina los archivos que el cambio creó.
pub fn undo(sb: &Sandbox, cs: &ChangeSet, restore_id: &str) -> Result<()> {
    let restored = project_manager::restore(sb, restore_id)?;
    for c in &cs.changes {
        if c.new_content.is_some() && !restored.contains(&c.path) {
            let _ = sb.delete(&c.path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sb() -> (tempfile::TempDir, Sandbox) {
        let d = tempfile::tempdir().unwrap();
        let s = Sandbox::new(d.path()).unwrap();
        (d, s)
    }
    fn edit(path: &str, c: &str) -> ChangeSet {
        ChangeSet {
            changes: vec![FileChange {
                path: path.into(),
                new_content: Some(c.into()),
            }],
        }
    }
    const OK: Approval = Approval {
        approved: true,
        allow_delete: false,
    };

    #[test]
    fn diff_shows_changes() {
        let (_d, s) = sb();
        s.write("a.rs", "uno\n").unwrap();
        let d = preview_diff(&s, &edit("a.rs", "dos\n")).unwrap();
        assert!(d.contains("-uno") && d.contains("+dos"));
    }

    #[test]
    fn requires_approval() {
        let (_d, s) = sb();
        let r = apply(
            &s,
            &edit("a", "x"),
            &Approval {
                approved: false,
                allow_delete: false,
            },
            "r1",
        );
        assert!(r.is_err());
        assert!(s.read("a").is_err());
    }

    #[test]
    fn delete_needs_explicit_permission() {
        let (_d, s) = sb();
        s.write("a", "x").unwrap();
        let cs = ChangeSet {
            changes: vec![FileChange {
                path: "a".into(),
                new_content: None,
            }],
        };
        assert!(apply(&s, &cs, &OK, "r1").is_err());
        assert_eq!(s.read("a").unwrap(), "x");
        apply(
            &s,
            &cs,
            &Approval {
                approved: true,
                allow_delete: true,
            },
            "r2",
        )
        .unwrap();
        assert!(s.read("a").is_err());
    }

    #[test]
    fn apply_then_undo() {
        let (_d, s) = sb();
        s.write("a", "old").unwrap();
        let cs = ChangeSet {
            changes: vec![
                FileChange {
                    path: "a".into(),
                    new_content: Some("new".into()),
                },
                FileChange {
                    path: "b".into(),
                    new_content: Some("created".into()),
                },
            ],
        };
        apply(&s, &cs, &OK, "r1").unwrap();
        assert_eq!(s.read("a").unwrap(), "new");
        undo(&s, &cs, "r1").unwrap();
        assert_eq!(s.read("a").unwrap(), "old");
        assert!(s.read("b").is_err());
    }

    #[test]
    fn escaping_path_blocks_whole_set() {
        let (_d, s) = sb();
        let cs = ChangeSet {
            changes: vec![
                FileChange {
                    path: "ok".into(),
                    new_content: Some("x".into()),
                },
                FileChange {
                    path: "../bad".into(),
                    new_content: Some("x".into()),
                },
            ],
        };
        assert!(apply(&s, &cs, &OK, "r1").is_err());
        assert!(s.read("ok").is_err(), "no debe aplicarse nada");
    }
}
