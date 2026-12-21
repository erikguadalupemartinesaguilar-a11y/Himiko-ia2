//! Terminal controlada: sin shell, solo ejecutables permitidos, con tiempo máximo y cancelación.
//!
//! Diseño (portable entre Windows, Linux y Android):
//! - `echo`, `pwd`, `ls` y `cat` se implementan dentro de Rust. No dependen de que el dispositivo
//!   tenga esos ejecutables (Windows no los tiene y en Android dependen del fabricante) y, al ser
//!   internos, quedan confinados al directorio del proyecto (incluidos los enlaces simbólicos).
//! - El resto (`git`, `cargo`, `gradle`…) se ejecuta como proceso hijo directo, nunca mediante un
//!   shell, con salida limitada, tiempo máximo y cancelación.
//! - Importante: `cargo`, `gradle`, `node` y `python3` ejecutan código arbitrario del proyecto por
//!   naturaleza (scripts de compilación, `-c`, `-e`…). Esta terminal evita la inyección de shell y
//!   la salida del proyecto en los argumentos, pero **no es un sandbox del sistema operativo**.
use himiko_core::{HimikoError, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const ALLOWED: &[&str] = &[
    "git",
    "cargo",
    "gradle",
    "./gradlew",
    "ls",
    "pwd",
    "echo",
    "cat",
    "rustc",
    "node",
    "python3",
];
/// Comandos resueltos internamente (sin proceso hijo).
const BUILTINS: &[&str] = &["echo", "pwd", "ls", "cat"];
const FORBIDDEN_CHARS: &[char] = &[';', '|', '&', '>', '<', '`', '$', '\n', '(', ')'];
/// Máximo de salida conservada por flujo (stdout/stderr).
const MAX_OUTPUT: usize = 1024 * 1024;
/// Tamaño máximo de un archivo que `cat` acepta.
const MAX_CAT_BYTES: u64 = 1024 * 1024;
/// Subcomandos de git que permiten ejecutar órdenes arbitrarias o alterar su configuración.
const DENIED_GIT_SUBCOMMANDS: &[&str] = &[
    "config",
    "submodule",
    "difftool",
    "mergetool",
    "filter-branch",
    "bisect",
    "instaweb",
    "daemon",
    "credential",
    "send-email",
];

/// Divide un comando en argumentos (admite comillas simples/dobles) sin invocar ningún shell.
pub fn parse(cmd: &str) -> Result<Vec<String>> {
    let (mut args, mut cur, mut quote) = (vec![], String::new(), None::<char>);
    let mut in_arg = false;
    for ch in cmd.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(ch);
                in_arg = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut cur));
                    in_arg = false;
                }
            }
            (None, c) if FORBIDDEN_CHARS.contains(&c) => {
                return Err(HimikoError::Security(format!(
                    "carácter no permitido: {c:?}"
                )));
            }
            (None, c) => {
                cur.push(c);
                in_arg = true;
            }
        }
    }
    if quote.is_some() {
        return Err(HimikoError::Security("comillas sin cerrar".into()));
    }
    if in_arg {
        args.push(cur);
    }
    if args.is_empty() {
        return Err(HimikoError::Invalid("comando vacío".into()));
    }
    Ok(args)
}

/// `true` si el texto, interpretado como ruta, saldría del directorio del proyecto.
/// Cubre rutas absolutas POSIX y Windows (`/x`, `\x`, `C:\x`, `C:x`) y `..` con ambos separadores.
fn escapes_project(a: &str) -> bool {
    let b = a.as_bytes();
    a.starts_with('/')
        || a.starts_with('\\')
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || a.split(['/', '\\']).any(|p| p == "..")
}

/// Una opción como `--manifest-path=../x` o `--git-dir=/x` también lleva una ruta tras el `=`.
fn arg_escapes_project(a: &str) -> bool {
    if escapes_project(a) || a.to_ascii_lowercase().starts_with("file:") {
        return true;
    }
    match a.split_once('=') {
        Some((_, v)) => escapes_project(v) || v.to_ascii_lowercase().starts_with("file:"),
        None => false,
    }
}

pub fn validate(args: &[String]) -> Result<()> {
    let Some(first) = args.first() else {
        return Err(HimikoError::Invalid("comando vacío".into()));
    };
    if !ALLOWED.contains(&first.as_str()) {
        return Err(HimikoError::Security(format!(
            "comando no permitido: {first}"
        )));
    }
    if first.as_str() == "git" {
        if args.iter().any(|a| {
            a == "--upload-pack"
                || a == "--receive-pack"
                || a.starts_with("--exec")
                || a.starts_with("--config-env")
                || a == "-c"
        }) {
            return Err(HimikoError::Security("opción de git no permitida".into()));
        }
        let mut it = args[1..].iter();
        while let Some(a) = it.next() {
            if a == "-C" {
                it.next();
                continue;
            }
            if a.starts_with('-') {
                continue;
            }
            if DENIED_GIT_SUBCOMMANDS.contains(&a.as_str()) {
                return Err(HimikoError::Security(format!(
                    "subcomando de git no permitido: {a}"
                )));
            }
            break;
        }
    }
    // `echo` solo imprime texto: lo que parece una ruta es texto, no un acceso a archivos.
    // Para el resto, ningún argumento puede apuntar fuera del proyecto.
    if first.as_str() != "echo" && args[1..].iter().any(|a| arg_escapes_project(a)) {
        return Err(HimikoError::Security(
            "rutas fuera del proyecto no permitidas".into(),
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub timed_out: bool,
    /// La salida superó el límite y se recortó.
    pub truncated: bool,
}

fn io_err(what: &str, e: std::io::Error) -> HimikoError {
    HimikoError::Invalid(format!("{what}: {e}"))
}

/// Resuelve `rel` dentro de `cwd` siguiendo enlaces simbólicos y comprueba que no salga del proyecto.
fn resolve_in(cwd: &Path, rel: &str) -> Result<PathBuf> {
    if arg_escapes_project(rel) {
        return Err(HimikoError::Security(
            "rutas fuera del proyecto no permitidas".into(),
        ));
    }
    let root = cwd.canonicalize().map_err(|e| io_err("proyecto", e))?;
    let full = root
        .join(rel)
        .canonicalize()
        .map_err(|e| HimikoError::NotFound(format!("{rel}: {e}")))?;
    if !full.starts_with(&root) {
        return Err(HimikoError::Security(
            "rutas fuera del proyecto no permitidas".into(),
        ));
    }
    Ok(full)
}

fn builtin_echo(args: &[String]) -> String {
    let (newline, rest) = match args.first() {
        Some(a) if a == "-n" => (false, &args[1..]),
        _ => (true, args),
    };
    let mut s = rest.join(" ");
    if newline {
        s.push('\n');
    }
    s
}

fn builtin_ls(cwd: &Path, args: &[String]) -> Result<String> {
    let (mut all, mut long) = (false, false);
    let mut targets: Vec<&str> = vec![];
    for a in args {
        if a.starts_with('-') && a.len() > 1 {
            for f in a[1..].chars() {
                match f {
                    'a' | 'A' => all = true,
                    'l' => long = true,
                    '1' => {}
                    _ => {
                        return Err(HimikoError::Invalid(format!(
                            "ls: opción no soportada: -{f} (admite -a, -l, -1)"
                        )))
                    }
                }
            }
        } else {
            targets.push(a);
        }
    }
    if targets.is_empty() {
        targets.push(".");
    }
    let multiple = targets.len() > 1;
    let mut out = String::new();
    for (i, t) in targets.iter().enumerate() {
        let p = resolve_in(cwd, t)?;
        if multiple {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&format!("{t}:\n"));
        }
        let mut rows: Vec<(String, bool, u64)> = vec![];
        if p.is_dir() {
            for e in std::fs::read_dir(&p).map_err(|e| io_err(t, e))? {
                let e = e.map_err(|e| io_err(t, e))?;
                let name = e.file_name().to_string_lossy().into_owned();
                if !all && name.starts_with('.') {
                    continue;
                }
                let md = e.metadata().map_err(|e| io_err(&name, e))?;
                rows.push((name, md.is_dir(), md.len()));
            }
        } else {
            let md = std::fs::metadata(&p).map_err(|e| io_err(t, e))?;
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| (*t).to_string());
            rows.push((name, false, md.len()));
        }
        rows.sort();
        for (name, is_dir, size) in rows {
            if long {
                out.push_str(&format!(
                    "{} {:>10} {}\n",
                    if is_dir { 'd' } else { '-' },
                    size,
                    name
                ));
            } else {
                out.push_str(&name);
                out.push('\n');
            }
        }
    }
    Ok(out)
}

fn builtin_cat(cwd: &Path, args: &[String]) -> Result<String> {
    if args.is_empty() {
        return Err(HimikoError::Invalid(
            "cat: indica al menos un archivo".into(),
        ));
    }
    let mut out = String::new();
    for a in args {
        if a.starts_with('-') && a.len() > 1 {
            return Err(HimikoError::Invalid(format!(
                "cat: opción no soportada: {a}"
            )));
        }
        let p = resolve_in(cwd, a)?;
        let md = std::fs::metadata(&p).map_err(|e| io_err(a, e))?;
        if !md.is_file() {
            return Err(HimikoError::Invalid(format!("cat: {a}: no es un archivo")));
        }
        if md.len() > MAX_CAT_BYTES {
            return Err(HimikoError::Invalid(format!(
                "cat: {a}: supera {MAX_CAT_BYTES} bytes"
            )));
        }
        let bytes = std::fs::read(&p).map_err(|e| io_err(a, e))?;
        out.push_str(&String::from_utf8_lossy(&bytes));
    }
    Ok(out)
}

fn run_builtin(cwd: &Path, args: &[String]) -> Result<Output> {
    let rest = &args[1..];
    let res = match args[0].as_str() {
        "echo" => Ok(builtin_echo(rest)),
        // La raíz del proyecto; no se revela la ruta real del dispositivo.
        "pwd" => Ok("/\n".to_string()),
        "ls" => builtin_ls(cwd, rest),
        _ => builtin_cat(cwd, rest),
    };
    match res {
        Ok(stdout) => Ok(Output {
            stdout,
            stderr: String::new(),
            exit_code: Some(0),
            cancelled: false,
            timed_out: false,
            truncated: false,
        }),
        // Una violación de seguridad sigue siendo un error (403); un fallo normal es salida de error.
        Err(e @ HimikoError::Security(_)) => Err(e),
        Err(e) => Ok(Output {
            stdout: String::new(),
            stderr: format!("{e}\n"),
            exit_code: Some(1),
            cancelled: false,
            timed_out: false,
            truncated: false,
        }),
    }
}

/// Lector en segundo plano: vacía la tubería mientras el proceso corre (si no, un proceso que
/// escribe más de ~64 KB se bloquearía hasta el tiempo máximo) y conserva como mucho `MAX_OUTPUT`.
struct Drain {
    buf: Arc<Mutex<Vec<u8>>>,
    truncated: Arc<AtomicBool>,
    handle: thread::JoinHandle<()>,
}

fn drain<R: Read + Send + 'static>(mut r: R) -> Drain {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let truncated = Arc::new(AtomicBool::new(false));
    let (b, t) = (Arc::clone(&buf), Arc::clone(&truncated));
    let handle = thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut v) = b.lock() {
                        let room = MAX_OUTPUT.saturating_sub(v.len());
                        if n > room {
                            t.store(true, Ordering::Relaxed);
                        }
                        v.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
        }
    });
    Drain {
        buf,
        truncated,
        handle,
    }
}

/// Espera (con un máximo) a que termine el lector. Un proceso nieto que conserve la tubería abierta
/// no debe poder colgar la petición: pasado el plazo se devuelve lo leído hasta ese momento.
fn finish(d: Option<Drain>, grace: Duration) -> (String, bool) {
    let Some(d) = d else {
        return (String::new(), false);
    };
    let t = Instant::now();
    while !d.handle.is_finished() && t.elapsed() < grace {
        thread::sleep(Duration::from_millis(5));
    }
    let bytes = d.buf.lock().map(|b| b.to_vec()).unwrap_or_default();
    (
        String::from_utf8_lossy(&bytes).into_owned(),
        d.truncated.load(Ordering::Relaxed),
    )
}

fn is_secret_name(name: &str) -> bool {
    const WORDS: &[&str] = &["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"];
    let up = name.to_ascii_uppercase();
    WORDS.iter().any(|w| up.contains(w))
}

/// Elimina del entorno del proceso hijo las variables que parecen secretos del servidor.
fn scrub_env(cmd: &mut Command) {
    for (k, _) in std::env::vars_os() {
        if is_secret_name(&k.to_string_lossy()) {
            cmd.env_remove(&k);
        }
    }
}

pub fn run(cwd: &Path, cmd: &str, timeout: Duration, cancel: &AtomicBool) -> Result<Output> {
    let args = parse(cmd)?;
    validate(&args)?;
    if BUILTINS.contains(&args[0].as_str()) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Output {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: None,
                cancelled: true,
                timed_out: false,
                truncated: false,
            });
        }
        return run_builtin(cwd, &args);
    }
    let mut command = Command::new(&args[0]);
    command
        .args(&args[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scrub_env(&mut command);
    let mut child = command.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            HimikoError::Invalid(format!(
                "{} no está instalado o no está en el PATH de este dispositivo",
                args[0]
            ))
        } else {
            HimikoError::Invalid(format!("no se pudo ejecutar {}: {e}", args[0]))
        }
    })?;
    let out_d = child.stdout.take().map(drain);
    let err_d = child.stderr.take().map(drain);
    let start = Instant::now();
    let (mut cancelled, mut timed_out) = (false, false);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(HimikoError::Invalid(e.to_string()));
            }
        }
        cancelled = cancel.load(Ordering::Relaxed);
        timed_out = start.elapsed() > timeout;
        if cancelled || timed_out {
            let _ = child.kill();
            break child.wait().ok();
        }
        thread::sleep(Duration::from_millis(10));
    };
    let grace = Duration::from_secs(2);
    let (stdout, t1) = finish(out_d, grace);
    let (stderr, t2) = finish(err_d, grace);
    Ok(Output {
        stdout,
        stderr,
        exit_code: status.and_then(|s| s.code()),
        cancelled,
        timed_out,
        truncated: t1 || t2,
    })
}

/// ¿Existe el ejecutable en el PATH? No se ejecuta nada (p. ej. `gradle --version` arranca una JVM).
fn in_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(&paths).any(|dir| {
        exts.iter()
            .any(|e| dir.join(format!("{name}{e}")).is_file())
    })
}

/// Herramientas realmente presentes en el dispositivo (no se asume nada).
/// Los comandos internos siempre están; los externos se buscan en el PATH.
pub fn detect_capabilities() -> Vec<(&'static str, bool)> {
    ALLOWED
        .iter()
        .filter(|c| !c.starts_with("./"))
        .map(|c| (*c, BUILTINS.contains(c) || in_path(c)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec(d: &Path, cmd: &str) -> Result<Output> {
        run(d, cmd, Duration::from_secs(5), &AtomicBool::new(false))
    }

    /// `python3` real y utilizable (en Windows puede existir solo el atajo de la Tienda).
    fn python_works() -> bool {
        Command::new("python3")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    #[test]
    fn parses_quotes() {
        assert_eq!(
            parse("git commit -m 'hola mundo'").unwrap(),
            vec!["git", "commit", "-m", "hola mundo"]
        );
    }

    #[test]
    fn rejects_injection() {
        for bad in [
            "ls; rm -rf /",
            "ls | cat",
            "echo $(id)",
            "ls && pwd",
            "echo `id`",
            "cat > x",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_unlisted_commands_and_paths() {
        assert!(validate(&parse("rm -rf x").unwrap()).is_err());
        assert!(validate(&parse("sudo ls").unwrap()).is_err());
        assert!(validate(&parse("cat /etc/passwd").unwrap()).is_err());
        assert!(validate(&parse("cat ../x").unwrap()).is_err());
        assert!(validate(&parse("git -c core.sshCommand=x fetch").unwrap()).is_err());
    }

    #[test]
    fn rejects_windows_style_and_option_value_paths() {
        for bad in [
            r"cat ..\secreto.txt",
            r"cat sub\..\..\x",
            r"cat C:\Windows\win.ini",
            r"cat \\servidor\share",
            "cargo build --manifest-path=../otro/Cargo.toml",
            "git --git-dir=/tmp/x status",
            "git clone file:///tmp/repo",
        ] {
            let args = parse(bad).unwrap();
            assert!(
                matches!(validate(&args), Err(HimikoError::Security(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn rejects_dangerous_git_subcommands_but_allows_normal_ones() {
        for bad in [
            "git config alias.x !id",
            "git submodule foreach id",
            "git -C . config user.name x",
            "git rebase --exec id",
        ] {
            assert!(validate(&parse(bad).unwrap()).is_err(), "{bad}");
        }
        for ok in [
            "git status",
            "git commit -m config",
            "git log --oneline",
            "git -C . status",
        ] {
            assert!(validate(&parse(ok).unwrap()).is_ok(), "{ok}");
        }
    }

    #[test]
    fn echo_runs_internally() {
        let d = tempfile::tempdir().unwrap();
        let o = exec(d.path(), "echo hola").unwrap();
        assert_eq!(o.stdout.trim(), "hola");
        assert_eq!(o.exit_code, Some(0));
        let o = exec(d.path(), "echo -n a b").unwrap();
        assert_eq!(o.stdout, "a b");
    }

    #[test]
    fn echo_accepts_text_that_looks_like_a_path() {
        let d = tempfile::tempdir().unwrap();
        let o = exec(d.path(), "echo /etc/passwd ../x").unwrap();
        assert_eq!(o.stdout.trim(), "/etc/passwd ../x");
        assert_eq!(o.exit_code, Some(0));
    }

    #[test]
    fn runs_allowed_command() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f.txt"), "x").unwrap();
        std::fs::write(d.path().join(".oculto"), "x").unwrap();
        let o = exec(d.path(), "ls").unwrap();
        assert!(o.stdout.contains("f.txt") && o.exit_code == Some(0));
        assert!(!o.stdout.contains(".oculto"));
        assert!(exec(d.path(), "ls -a").unwrap().stdout.contains(".oculto"));
        assert!(exec(d.path(), "ls -l").unwrap().stdout.contains("f.txt"));
    }

    #[test]
    fn ls_and_cat_report_normal_errors_as_output() {
        let d = tempfile::tempdir().unwrap();
        let o = exec(d.path(), "cat no_existe.txt").unwrap();
        assert_eq!(o.exit_code, Some(1));
        assert!(!o.stderr.is_empty());
        let o = exec(d.path(), "ls -Z").unwrap();
        assert_eq!(o.exit_code, Some(1));
    }

    #[test]
    fn cat_reads_files_inside_project() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub").join("a.txt"), "contenido").unwrap();
        let o = exec(d.path(), "cat sub/a.txt").unwrap();
        assert_eq!(o.stdout, "contenido");
        assert_eq!(exec(d.path(), "pwd").unwrap().stdout.trim(), "/");
    }

    #[cfg(unix)]
    #[test]
    fn cat_and_ls_do_not_follow_symlinks_out_of_project() {
        let fuera = tempfile::tempdir().unwrap();
        std::fs::write(fuera.path().join("secreto.txt"), "no").unwrap();
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(fuera.path().join("secreto.txt"), d.path().join("enlace"))
            .unwrap();
        std::os::unix::fs::symlink(fuera.path(), d.path().join("dir_enlace")).unwrap();
        assert!(matches!(
            exec(d.path(), "cat enlace"),
            Err(HimikoError::Security(_))
        ));
        assert!(matches!(
            exec(d.path(), "ls dir_enlace"),
            Err(HimikoError::Security(_))
        ));
    }

    #[test]
    fn drain_caps_output_and_never_blocks() {
        let d = drain(std::io::Cursor::new(vec![b'x'; 3 * MAX_OUTPUT]));
        let (s, truncated) = finish(Some(d), Duration::from_secs(10));
        assert_eq!(s.len(), MAX_OUTPUT);
        assert!(truncated);
    }

    #[test]
    fn detect_capabilities_marks_builtins_available() {
        let caps = detect_capabilities();
        for b in BUILTINS {
            assert!(caps.iter().any(|(n, ok)| n == b && *ok), "{b}");
        }
        assert!(!caps.iter().any(|(n, _)| n.starts_with("./")));
    }

    #[test]
    fn missing_tool_is_a_clear_invalid_error_not_404() {
        // `./gradlew` está permitido pero no existe en un proyecto vacío.
        let d = tempfile::tempdir().unwrap();
        let r = run(
            d.path(),
            "./gradlew --version",
            Duration::from_secs(5),
            &AtomicBool::new(false),
        );
        assert!(matches!(r, Err(HimikoError::Invalid(_))));
    }

    #[test]
    fn cancel_stops_process() {
        if !python_works() {
            eprintln!("python3 no disponible: se omite esta prueba");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&cancel);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            c2.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let o = run(
            d.path(),
            "python3 -c 'import time; time.sleep(30)'",
            Duration::from_secs(20),
            &cancel,
        )
        .unwrap();
        t.join().unwrap();
        assert!(o.cancelled);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn timeout_stops_process() {
        if !python_works() {
            eprintln!("python3 no disponible: se omite esta prueba");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let o = run(
            d.path(),
            "python3 -c 'import time; time.sleep(30)'",
            Duration::from_millis(300),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(o.timed_out);
    }

    #[test]
    fn large_output_does_not_deadlock() {
        if !python_works() {
            eprintln!("python3 no disponible: se omite esta prueba");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let o = run(
            d.path(),
            "python3 -c 'print(\"x\" * 3000000)'",
            Duration::from_secs(20),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!o.timed_out);
        assert_eq!(o.exit_code, Some(0));
        assert!(o.truncated);
    }

    #[test]
    fn secret_looking_variables_are_detected() {
        for n in [
            "OPENAI_API_KEY",
            "github_token",
            "HIMIKO_MASTER_SECRET",
            "DB_PASSWORD",
        ] {
            assert!(is_secret_name(n), "{n}");
        }
        for n in ["PATH", "HOME", "JAVA_HOME", "ANDROID_NDK_HOME"] {
            assert!(!is_secret_name(n), "{n}");
        }
    }
}
