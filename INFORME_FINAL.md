# INFORME FINAL — Auditoría de HIMIKO AI HUB

Fecha: 18/12/2026 · Rama de trabajo prevista: `android-apk-build` · Solo se trabajó sobre el ZIP local (sin push, sin tocar `main`).

## 0. Lo más importante (léelo primero)

**En este entorno de auditoría no pude compilar ni ejecutar nada.** No había red, ni `cargo`/`rustc`/`rustup`, ni `pnpm`, ni Android SDK/NDK (Node y Java sí; sin acceso a crates.io ni npm).

Por eso:

- **No se ejecutó ninguna** de estas verificaciones: `cargo fmt`, `cargo clippy`, `cargo test`, `pnpm install`, `tsc`, `pnpm build`, compilación de Tauri, compilación del APK, verificación de ABI/firma del APK.
- **No existe ningún APK** en esta entrega. No lo he compilado y no voy a fingir que sí.
- Todos los cambios de Rust están **escritos sin compilador**. Revisé la sintaxis, los tipos y los lints a mano y comprobé que los delimitadores están balanceados, pero **puede haber errores de compilación, de clippy o de formato (`rustfmt`)** que solo aparecerán al ejecutar `cargo`. Es el primer paso que debes dar (sección 5).
- Las pruebas nuevas que añadí **no se han ejecutado**. Los resultados "esperados" que describo son lo que el código debería hacer, no resultados medidos.

Lo único que sí ejecuté de verdad (Python 3): validación de `package.json`, `tauri.conf.json`, `capabilities/default.json` y del YAML del workflow; `py_compile` de `scripts/patch_android_manifest.py`; ejecución real de ese script contra un `AndroidManifest.xml` sintético (resultado correcto y idempotente: añade `networkSecurityConfig`, `allowBackup="false"`, elimina `usesCleartextTraffic`); y simulación de la comprobación de ABI con `grep`.

## 1. Discrepancia entre lo que me describiste y el ZIP

El ZIP recibido **no contenía** los arreglos que dices haber hecho:

| Descrito por ti | Estado en el ZIP |
|---|---|
| `echo` interno + pruebas `echo_runs_internally`, `echo_accepts_text_that_looks_like_a_path` | Ausente (la terminal original lanzaba `echo` como proceso) |
| `crates/git-engine/build.rs` (Advapi32) | Ausente |
| Normalización `\r\n` en pruebas de `git-engine` | Ausente |

Los he **vuelto a implementar** (con las mismas pruebas de nombre, y más). Si tu copia local ya los tiene, revisa el diff antes de sustituir: puede que tu versión difiera de la mía.

## 2. Problemas encontrados y correcciones aplicadas

### A. Terminal (`crates/terminal/src/lib.rs`, reescrito)

| # | Problema | Corrección |
|---|---|---|
| A1 | **Causa del 404 en `/api/projects/{id}/terminal`**: `echo` no existe como ejecutable en Windows; el `spawn` fallaba y se convertía en `HimikoError::NotFound` → HTTP 404, indistinguible de "ruta inexistente". | `echo`, `pwd`, `ls`, `cat` se implementan **dentro de Rust** (portables en Windows/Linux/Android). Una herramienta externa que falta ahora da `Invalid` → **400** con mensaje claro ("X no está instalado o no está en el PATH"). |
| A2 | `runs_allowed_command` fallaba en Windows (`ls` no existe). | `ls` es interno; la prueba funciona igual en todos los sistemas. |
| A3 | **Bloqueo por salida grande**: las tuberías no se leían mientras el proceso corría; un proceso que escribía >~64 KB se quedaba bloqueado hasta el tiempo máximo. | Hilos lectores que vacían stdout/stderr en paralelo, con tope de 1 MiB por flujo (`truncated` en la respuesta). Un proceso nieto que retenga la tubería ya no puede colgar la petición (plazo de gracia de 2 s). |
| A4 | Validación de rutas incompleta: no cubría `..\x`, `C:\x`, `\\srv\x` (Windows) ni `--manifest-path=../x` / `--git-dir=/x` / `file:///…`. | `escapes_project` / `arg_escapes_project` cubren ambos separadores, letras de unidad, UNC, valores tras `=` y URLs `file:`. |
| A5 | `echo` rechazaba texto que parecía ruta. | `echo` está exento de la validación de rutas (solo imprime); el resto sigue validado. |
| A6 | `ls`/`cat` internos podrían seguir enlaces simbólicos fuera del proyecto. | `resolve_in` canonicaliza y exige `starts_with(raíz)`; `cat` limitado a 1 MiB. `pwd` imprime `/` (no revela la ruta real del dispositivo). |
| A7 | `git` permitía subcomandos que ejecutan órdenes (`config alias.x !cmd`, `submodule foreach`, `bisect run`, `difftool`…). | Lista de subcomandos denegados + `--config-env`, `--receive-pack`. **Es un recorte de funciones deliberado** (seguridad); `git config` ya no funciona desde la terminal. |
| A8 | Los procesos hijos heredaban el entorno completo (posibles claves del servidor). | Se eliminan las variables cuyo nombre contiene KEY/TOKEN/SECRET/PASSWORD/PASSWD/CREDENTIAL. |
| A9 | `detect_capabilities` ejecutaba `gradle --version` (arranca una JVM) en cada carga de la pantalla. | Se busca en el `PATH` sin ejecutar nada. |
| A10 | `cancel_stops_process` dependía de `python3` y de una carrera. | Cancelación real desde otro hilo; las pruebas con `python3` se omiten con aviso si no hay un `python3` utilizable (Windows con atajo de la Tienda). |

Servidor: `/api/projects/:id/terminal` devuelve además `cancelled` y `truncated`. UI (`terminal.tsx`) muestra "cancelado", "salida recortada" y el texto actualizado.

Pruebas añadidas (no ejecutadas): `echo_runs_internally`, `echo_accepts_text_that_looks_like_a_path`, `runs_allowed_command` (con `-a`/`-l`), `rejects_windows_style_and_option_value_paths`, `rejects_dangerous_git_subcommands_but_allows_normal_ones`, `ls_and_cat_report_normal_errors_as_output`, `cat_reads_files_inside_project`, `cat_and_ls_do_not_follow_symlinks_out_of_project` (solo Unix), `drain_caps_output_and_never_blocks`, `detect_capabilities_marks_builtins_available`, `missing_tool_is_a_clear_invalid_error_not_404`, `cancel_stops_process`, `timeout_stops_process`, `large_output_does_not_deadlock`, `secret_looking_variables_are_detected`; y ampliación de `api.rs` (cat/ls vía API, 403 con rutas de Windows y `..`, 400 con herramienta ausente).

### B. Servidor / comunicación con la interfaz

| # | Problema | Corrección |
|---|---|---|
| B1 | **CORS sin `PUT`**: la interfaz guarda archivos con `PUT` (editor, "Nuevo archivo") desde otro origen (`tauri.localhost` → `127.0.0.1:8787`). La preflight fallaría y **no se podría guardar nada en la app**. Las pruebas Rust no lo detectaban (no son un navegador). | `PUT` añadido a `allow_methods`. Prueba nueva `cors_permite_put_para_guardar_archivos_desde_la_interfaz`. |
| B2 | La importación de ZIP caía en el límite por defecto de Axum (2 MB). | `DefaultBodyLimit` de 64 MiB solo en esa ruta. |
| B3 | `himiko-server` (binario) podía escuchar en una IP no local sin token. | Se rechaza `HIMIKO_ADDR` no local si no hay `HIMIKO_API_TOKEN`. |
| B4 | `net::send` solo tenía timeout de conexión: un servidor mudo colgaba la petición indefinidamente. | `tokio::time::timeout` de 120 s en peticiones no-streaming. |

### C. Seguridad de datos

| # | Problema | Corrección |
|---|---|---|
| C1 | **Pérdida de datos en `EncryptedFileStore`**: `read_map` trataba *cualquier* error de lectura como "sin secretos"; el siguiente `put` sobrescribía y borraba todas las claves guardadas. | Solo `NotFound` equivale a vacío; los demás errores (permisos, JSON dañado) se propagan y no se sobrescribe. |
| C2 | Escritura no atómica del almacén de secretos; sin permisos restrictivos. | Escritura temporal + `rename`; `0600` en Unix. |
| C3 | `file-manager::resolve` usaba `exists()` (sigue enlaces): un enlace simbólico **colgante** dentro del proyecto apuntando fuera permitía que `write` creara archivos fuera de la raíz (vía ZIP importado o clon). | `symlink_metadata` + canonicalización: se rechaza. Prueba nueva (Unix). |
| C4 | `import_zip`: sin límite de tamaño descomprimido (bomba ZIP → memoria del teléfono) y **descartaba en silencio todo archivo no UTF-8** (`gradle-wrapper.jar`, imágenes…), aunque `export_zip` sí los exportaba. | Límites (20 000 entradas, 25 MiB/archivo, 200 MiB total) y escritura binaria (`Sandbox::write_bytes`). Pruebas nuevas. |
| C5 | El callback de credenciales de libgit2 enviaba el token a **cualquier** `origin` (p. ej. el de un proyecto importado) y reintentaba sin fin si se rechazaba. | Solo se envía a `https://github.com/`; un único intento. `valid_repo` ya no admite `..`/`.` como nombre. Pruebas nuevas. |

### D. Windows / compilación

- `crates/git-engine/build.rs`: enlaza `advapi32` solo si el **destino** es Windows (`CARGO_CFG_TARGET_OS`), por lo que no afecta a Linux ni a Android (incluso compilando desde Windows hacia Android).
- Pruebas de `git-engine`: lectura normalizando `\r\n`.
- `build:export` y `beforeBuildCommand` usaban `VAR=valor comando` (no funciona en cmd/PowerShell). Nuevo `scripts/build-export.mjs` (sin dependencias nuevas).
- `src-tauri/Cargo.toml`: `tokio` declara la feature `time` que el código usa (antes dependía de la unificación de features).

### E. Android y GitHub Actions

- `scripts/patch_android_manifest.py`: añade `android:allowBackup="false"`. Motivo: `master.key` está envuelta con una clave del Keystore que **no** se restaura en otro dispositivo; una copia de seguridad restaurada dejaría los secretos irrecuperables, y las claves API no deben viajar a la nube.
- `.github/workflows/android.yml`:
  - Disparador `push` ahora solo en `android-apk-build` (antes `main` y `v0/himiko-core-integration`); `workflow_dispatch` se mantiene.
  - APK **Release separado en dos pasos**: la compilación (`tauri android build`) **ya no recibe secretos**; solo el paso de `zipalign`/`apksigner` los recibe (así los `build.rs` de dependencias, Gradle y npm no pueden leer el keystore). Se borran el `.jks` y el APK alineado al terminar.
  - Verificación del APK Debug: falla si hay bibliotecas nativas de otra ABI distinta de `arm64-v8a`.
- `crates/apk-builder`: el workflow generado ejecuta `chmod +x gradlew` antes de usarlo.
- Documentación (`docs/GITHUB_ACTIONS.md`, `INSTALACION.md`, `LIMITACIONES.md`) actualizada a la rama y al comportamiento de la terminal.

## 3. Estado de las verificaciones obligatorias

| Verificación | Resultado |
|---|---|
| `cargo fmt --all -- --check` | **No ejecutado** (sin `cargo`). Riesgo real de diferencias de formato en lo que escribí. |
| `cargo clippy --workspace --all-targets -- -D warnings` | **No ejecutado.** |
| `cargo test --workspace --locked` | **No ejecutado.** |
| `pnpm install --frozen-lockfile` | **No ejecutado** (sin red). Comprobado a mano que `pnpm-lock.yaml` coincide con `package.json` (no cambié dependencias). |
| `pnpm exec tsc --noEmit` / `pnpm build` | **No ejecutado.** Solo cambié `terminal.tsx` (tipos opcionales `cancelled?`/`truncated?`). |
| Compilación de Tauri | **No ejecutada.** |
| APK Debug ARM64 | **No compilado. No hay APK.** |
| Paquete, ABI, `.so`, firma del APK | **No verificable** (no hay APK). Las comprobaciones están en el workflow, sin ejecutar. |
| Android real (Keystore JNI, servidor en la app, WebView, `network_security_config`) | **Nunca probado** en dispositivo ni emulador, ni antes ni ahora. |
| Validación JSON/YAML/Python de configuración | **Sí** (ver sección 0). |
| Equilibrio de delimitadores en los 15 archivos Rust modificados | **Sí** (chequeo léxico; no sustituye a `rustc`). |

Las cifras que me diste (ai-providers 9, apk-builder 4, auto-ai 5, coding-agent 5, database 3, file-manager 4, github-manager 5, git-engine 6+1 ignorada) son de tu ejecución en Windows; no las he reproducido. **Ojo:** `file-manager`, `project-manager`, `security`, `apk-builder`, `git-engine`, `net` y `terminal` tienen ahora más pruebas y cambios de código, así que esos recuentos cambiarán.

## 4. Lo que NO resolví / limitaciones conocidas

1. **Nada compilado** (ver sección 0). Es el riesgo principal de esta entrega.
2. **Cancelación de la terminal desde la UI**: el crate la soporta (`AtomicBool`), pero la API HTTP no expone ninguna ruta de cancelación; solo actúa el tiempo máximo de 120 s. No lo añadí para no ampliar código sin compilador.
3. La terminal **no es un sandbox del SO**: `cargo`, `gradle`, `node` y `python3` ejecutan código del proyecto por naturaleza. Se protege contra inyección de shell y rutas fuera del proyecto, no contra código malicioso dentro del proyecto. Matar un proceso mata el hijo directo; procesos nietos podrían sobrevivir.
4. En Windows, `gradle`/`./gradlew` son `.bat`/`.cmd`: no se resuelven como ejecutables directos. En Android esas herramientas no existen.
5. **Clave maestra fuera de Android**: en escritorio queda en `master.key` con permisos 0600 (sin Keystore). Es una limitación documentada del diseño.
6. **Versiones de la plantilla Android** (Gradle 9.9.2, AGP 9.5.2, compileSdk 37, NDK 27.0.12077973) y `pnpm@12.3.4` en `packageManager`: tomadas del repositorio, **no verificadas** por mí. El workflow falla de forma explícita si la plantilla de Tauri no coincide.
7. **Auditoría desigual**: revisé a fondo `terminal`, `security`, `file-manager`, `project-manager`, `git-engine/remote`, `himiko-server` (router, CORS, token, rutas de proyectos/GitHub), `net`, `apk-builder`, `src-tauri`, el workflow, el script del manifiesto y `lib/api.ts`. **Solo hojeé** `ai-providers` (las claves viajan en cabeceras, no en la URL: correcto), `database`, `github-manager`. **No revisé línea a línea** `coding-agent`, `auto-ai`, `model-scanner`, `himiko-core` ni las 14 pantallas de la interfaz (salvo `terminal.tsx`). No garantizo que estén libres de errores.
8. La descarga de ZIP en la WebView usa `blob:` y puede no funcionar en Android (ya documentado en `LIMITACIONES.md`).
9. El runtime Tokio de `src-tauri` y su arranque del servidor no se han probado en Android; si `ndk_context` no está inicializado al abrir el estado, la app devolverá error en vez de arrancar con la clave sin proteger (diseño intencionado).

## 5. Cómo continuar (en tu PC Windows o en GitHub Actions)

Orden recomendado; **no declares nada como correcto hasta que pase**:

```bash
# 1) Núcleo Rust
cargo fmt --all                      # aplica el formato; luego revisa el diff
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked      # si falla algo, envíame la salida completa

# 2) Interfaz
pnpm install --frozen-lockfile
pnpm exec tsc --noEmit
pnpm build

# 3) APK Debug ARM64 (Linux/macOS con Android SDK + NDK 27.0.12077973 + JDK 21)
export NDK_HOME=$ANDROID_HOME/ndk/27.0.12077973 ANDROID_NDK_HOME=$NDK_HOME
pnpm tauri android init --ci
python3 scripts/patch_android_manifest.py
pnpm tauri android build --apk --debug --target aarch64 --ci
```

Con GitHub Actions: sube **solo** a la rama `android-apk-build` (`git push origin android-apk-build`). Descarga el artifact `himiko-ai-hub-debug-apk`; si falla, descarga `himiko-diagnostico` (contiene todos los registros) y envíamelo. El APK Release firmado es opcional (`workflow_dispatch` con `release = true` y los 4 secretos `KEYSTORE_BASE64`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`, `KEY_PASSWORD`; ver `docs/APK_PRODUCCION.md`).

Tras instalar el APK en un teléfono, lo primero que hay que comprobar (nada de esto está probado): que la app arranca, que `/api/health` responde (la UI debería cargar datos), que se puede **guardar un archivo en el editor** (corrección B1), que añadir una clave API sobrevive a cerrar y reabrir la app (Keystore + almacén de secretos) y que la pantalla Terminal ejecuta `echo hola` y `ls`.

## 6. Qué funciona realmente y qué no

**Cabe esperar que funcione (código revisado, pero sin ejecutar en esta sesión):** terminal controlada con comandos internos portables; confinamiento de rutas; almacén cifrado AES-256-GCM sin pérdida de datos; API local con token y CORS correcto para la UI; importación/exportación de ZIP con binarios; Git remoto por libgit2 solo hacia GitHub; workflows de Actions con firma aislada.

**No comprobado en absoluto:** cualquier cosa en Android real (Keystore por JNI, servidor embebido, WebView, tráfico cleartext a 127.0.0.1, compilación cruzada de OpenSSL/libgit2/SQLite con el NDK), el APK, y la interfaz completa.

**Limitaciones de diseño:** en Android no hay `git`/`cargo`/`gradle`/`node`/`python3`; el "APK Builder" no compila en el móvil (genera workflows para compilar en GitHub); no hay lectores PDF/DOCX, OCR ni búsqueda semántica (ver `docs/LIMITACIONES.md`).

## 7. Archivos modificados o añadidos

Modificados: `crates/terminal/src/lib.rs` (reescrito), `crates/security/src/lib.rs`, `crates/file-manager/src/lib.rs`, `crates/project-manager/src/lib.rs`, `crates/git-engine/src/{lib,remote}.rs`, `crates/himiko-server/src/{lib,main,projects,remote}.rs`, `crates/himiko-server/tests/{api,security}.rs`, `crates/net/src/lib.rs`, `crates/apk-builder/src/lib.rs`, `components/himiko/terminal.tsx`, `package.json`, `src-tauri/{Cargo.toml,tauri.conf.json}`, `scripts/patch_android_manifest.py`, `.github/workflows/android.yml`, `docs/{GITHUB_ACTIONS,INSTALACION,LIMITACIONES}.md`.

Añadidos: `crates/git-engine/build.rs`, `scripts/build-export.mjs`, `INFORME_FINAL.md`.

No modifiqué `Cargo.lock`, `pnpm-lock.yaml` ni dependencias.
