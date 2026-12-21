# Estado y limitaciones

Verificación anterior (otro entorno, ver `INFORME_FINAL.md` para la auditoría más reciente, que NO pudo compilar): `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` y
`cargo test --workspace` sin errores; `tsc --noEmit` y `next build` (exportación estática) sin errores;
`cargo check`/`clippy` de `src-tauri` en Linux; `cargo check`/`clippy -p security --target aarch64-linux-android`.

## Probado de verdad
- Todo el núcleo Rust (pruebas automáticas) y el servidor Axum arrancado de forma real (`/api/health`, `/api/stats`, `/api/providers`, crear proyecto).
- Git remoto sin binario externo (libgit2): clone/push/pull sobre transporte local y **clon HTTPS real desde GitHub** (`cargo test -p git-engine -- --include-ignored`).
- API local protegida: token por arranque (`x-himiko-token`) y CORS restringido a la interfaz de la app (pruebas `tests/security.rs`).
- Clave maestra: formato `v2:`, migración desde el formato antiguo en claro, atomicidad y error ante archivo corrupto.

## Escrito pero NO probado (no hay Android SDK/NDK ni dispositivo/emulador en este entorno)
- **Android Keystore (JNI)**: compila y pasa Clippy para `aarch64-linux-android`, pero nunca se ha ejecutado en un teléfono. Si `ndk_context` no estuviera inicializado al abrir el estado, la app devolvería un error en vez de arrancar con la clave sin proteger.
- **Inyección del token** en la WebView (`initialization_script`) y creación de la ventana por código: compila en Linux; sin probar en Android.
- **Compilación de OpenSSL incluido** (`openssl-sys` vendored) con el NDK para libgit2: configurada en el workflow, sin ejecutar.
- **APK**: no existe ningún APK compilado ni instalado. El workflow `android.yml` está sin ejecutar en GitHub; solo se validó con actionlint y simulando sus comprobaciones contra el proyecto que genera `tauri android init` (Gradle 9.9.2, AGP 9.5.2, compileSdk 37). OpenSSL 4.1 incluido + libgit2 se verificó con un clon HTTPS en Linux, no con el NDK.
- Servidor Axum dentro del proceso de Android, tráfico cleartext a 127.0.0.1 (`network_security_config.xml`), rutas de datos en `app_data_dir`.
- Descarga de ZIP exportado: usa un enlace `blob:`; las WebView de Android no siempre gestionan descargas, puede requerir un plugin de guardado de archivos.

## Limitaciones propias de Android
- **Terminal**: sin shell; solo comandos de una lista. `echo`, `pwd`, `ls` y `cat` están implementados dentro de Rust (portables y confinados al proyecto). `git`, `cargo`, `gradle`, `node`, `python3` no existen en Android: la pantalla los marca como no disponibles (se buscan en el PATH, sin ejecutarlos) y Git se hace por la API (libgit2). `cargo`/`gradle`/`node`/`python3` ejecutan código del proyecto por naturaleza: la terminal evita la inyección de shell pero no es un sandbox del sistema operativo.
- **APK Builder**: no se puede ejecutar Gradle/NDK en el teléfono. La alternativa real es generar el workflow de GitHub Actions y compilar en la nube.
- Android 10+ restringe ejecutar binarios descargados y el acceso a almacenamiento externo: los proyectos viven en el almacenamiento privado de la app.

## Aún NO implementado
- Lectores de PDF/DOCX, OCR y búsqueda semántica con embeddings.
- Resaltado de sintaxis en el editor (editor de texto simple).
- Pruebas contra proveedores de IA reales (OpenAI, Anthropic, Gemini…) y GitHub OAuth/PR/Actions: sin credenciales; probado solo con un proveedor local simulado.
- Las cuotas reales solo se muestran si el proveedor envía cabeceras (`x-ratelimit-*`, `anthropic-ratelimit-*`, `retry-after`); el uso «local» es una estimación de HIMIKO y nunca se presenta como cifra del proveedor.

## Renovación funcional (agentes, Centro de IA, proyectos y voz)

- **Gestor global de agentes** (`crates/agent-manager`, SQLite `agents.db`): reservas por tarea, estados disponible/ocupado/limitado/bloqueado, recuperación de reservas tras reinicio y liberación manual desde el Centro de IA. Chat, Auto AI, AI Team y Projects solo usan modelos verificados (`available=true`) y con agente libre.
- **Centro de IA** (`GET /api/ai-center`): estado de todos los agentes, proveedores, historial de uso separado por base (`local` vs `provider`), cuotas solo si están informadas, ejecuciones del equipo y botones para liberar agentes limitados o reservas recuperadas.
- **Precios honestos en el Explorador**: `free` (confirmado por el catálogo), `free_limited` (sufijo `:free` de OpenRouter, límites no detallados), `free_trial`, `paid` y `unknown`; «Requiere suscripción» se muestra si el catálogo lo indica. Re-escanear un proveedor deja sus modelos como «Sin probar» hasta volver a validarlos.
- **AI Team**: guarda cada paso como checkpoint (`team_runs`), prueba respaldos si un modelo está ocupado o falla y permite reanudar con `run_id` sin repetir pasos completados. `POST /api/multi` se eliminó (la comparación simultánea no encajaba con el gestor de reservas).
- **Projects**: tareas en lenguaje natural con consentimiento explícito, propuesta JSON + diff sin escribir archivos, aprobación/rechazo, checkpoints con restauración (borra los archivos creados después), ejecución de pruebas con detección de comando y autopilot con o sin aplicación automática. La generación usa el gestor de agentes y prueba respaldos; sigue necesitando un proveedor real o simulado para probarse de extremo a extremo.
- **Voz nativa Android**: `scripts/android/HimikoVoiceBridge.kt` (SpeechRecognizer + TextToSpeech en español) se inyecta en `MainActivity.kt` con `scripts/patch_android_bridge.py`, que también registra el botón Atrás físico mediante `window.__HIMIKO_HANDLE_BACK__()`. `lib/voice.ts` usa el puente `window.HimikoAndroid` si existe y cae a Web Speech API si no. El manifiesto declara los `<queries>` de reconocimiento y TTS.
- **Nada de esto se ha ejecutado en un dispositivo Android ni compilado con el NDK aquí**: el puente Kotlin, el parche de `MainActivity` y el workflow `android.yml` están escritos y los scripts se probaron contra un proyecto simulado, pero la compilación Android real queda para GitHub Actions.
- **Adjuntos:** solo documentos de texto y código (máx. 200 KB). Imágenes, PDF y Office **no** se procesan: el núcleo solo envía texto a los modelos.
