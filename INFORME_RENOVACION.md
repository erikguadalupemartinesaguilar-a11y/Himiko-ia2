# Renovación de HIMIKO AI HUB — informe de esta sesión

## 0. Lo importante primero

Igual que en la auditoría anterior, **este entorno no tiene `cargo`, `rustc`, `pnpm`, red ni Android SDK**. Por tanto:

- **No ejecuté** `cargo fmt`, `cargo clippy`, `cargo test`, `pnpm install`, `tsc` con tipos reales, `pnpm build` ni la compilación Android. **No hay APK** en esta entrega.
- Lo único que sí verifiqué: sintaxis TypeScript con `tsc` (sin errores de sintaxis; los tipos de React/SWR/lucide no estaban disponibles, así que **no** hay comprobación de tipos real), compilación y ejecución real de `scripts/patch_android_manifest.py` sobre un manifiesto de prueba (añade `RECORD_AUDIO` y `<queries>`, es idempotente), y balance de llaves/paréntesis en los dos archivos Rust tocados.
- Todo lo escrito está **sin compilar y sin probar en un dispositivo**. Primer paso obligatorio: ejecutar los comandos de la sección 5.

## 1. Qué cambió

**Interfaz (el chat es ahora la pantalla principal)**
- `components/himiko/chat/`: chat nuevo (respuestas en directo, Markdown propio sin dependencias, bloques de código con resaltado básico y botón copiar, copiar respuesta, regenerar, detener, editar mensajes, adjuntar documentos de texto, historial con búsqueda, renombrar y eliminar con diálogos propios porque `prompt`/`confirm` no son fiables en el WebView de Android).
- Selector de modelo en una hoja inferior (Automático arriba, agrupado por proveedor, gratis marcado).
- Menú lateral (cajón en móvil, fijo en pantallas anchas) con enlaces a **Conexiones y modelos**, **Herramientas** y **Ajustes**.
- Tema claro y oscuro (`Automático / Claro / Oscuro`), sin parpadeo al arrancar; `globals.css` limpiado (había dos bloques `.dark` solapados).
- Se eliminó el panel de estadísticas (`home-dashboard.tsx`) y `components/ui/button.tsx` (código muerto, sin importadores).
- `Herramientas`: las 10 pantallas avanzadas (explorador de modelos, IA automática, comparar modelos, equipo de IA, proyectos, archivos, editor, GitHub, terminal, generador de APK) siguen **intactas** y agrupadas en 3 categorías. No se eliminó ninguna función.
- `Conexiones y modelos`: flujo guiado por proveedor (Conectar → Probar → Buscar modelos) sobre los endpoints ya existentes; la gestión avanzada de claves (`ApiManager`) queda dentro de «Avanzado».
- Ajustes: tema, voz (velocidad, volumen, voz, lectura automática, prueba), permitir modelos de pago en Automático, resumen de privacidad.

**Voz** (`lib/voice.ts`)
- Lectura en voz alta con `speechSynthesis` (botón «Escuchar» por mensaje, lectura automática opcional, detener, velocidad/volumen).
- Dictado y «Conversación por voz» (escuchar → enviar → leer la respuesta → volver a escuchar) con `SpeechRecognition`. **Ver la limitación de la sección 4: en Android probablemente no esté disponible.**
- Permiso `RECORD_AUDIO` y `<queries>` del reconocimiento de voz añadidos al parche del manifiesto.

**Núcleo Rust (cambio mínimo, sin compilar)**
- `crates/database`: `truncate_from_message` + prueba `truncate_from_message_deletes_that_message_and_the_following`.
- `crates/himiko-server`: `ChatBody.edit_from: Option<String>` (editar un mensaje borra ese y los posteriores antes de reenviar).
- No toqué `Cargo.toml`, `Cargo.lock`, `package.json`, `pnpm-lock.yaml` ni `.github/workflows/android.yml`.

## 2. Qué NO está hecho

1. **Dictado nativo de Android.** Es la limitación más importante: el WebView normalmente no ofrece `SpeechRecognition`, así que el micrófono puede quedar sin función en el teléfono. Para que funcione de verdad hace falta un puente Kotlin (`SpeechRecognizer`) inyectado en el proyecto generado por `tauri android init`. No lo escribí a ciegas porque podría romper la compilación del APK y no hay forma de comprobarlo aquí.
2. **Imágenes, PDF y Office como adjuntos:** el núcleo solo envía texto.
3. **Reducción de dependencias:** `@vercel/analytics`, `@base-ui/react` y `class-variance-authority` ya no tienen ningún uso. No las quité porque el workflow usa `pnpm install --frozen-lockfile` y yo no puedo regenerar `pnpm-lock.yaml`. En tu equipo: `pnpm remove @vercel/analytics @base-ui/react class-variance-authority` y sube el lockfile.
4. **Tamaño del APK (40–80 MB):** sin APK no puedo medirlo.
5. **Verificación de proveedores** (Ollama, OpenAI, Anthropic, Gemini): usé los endpoints existentes; no probé ninguno con una clave real.
6. **Las otras 10 pantallas** conservan su aspecto anterior (solo cambió su nombre y su ubicación); no las rediseñé.
7. Sin pruebas automáticas de interfaz (no hay infraestructura de pruebas en el proyecto).

## 3. Archivos

Nuevos: `lib/voice.ts`, `lib/prefs.ts`, `components/himiko/{tools,connections}.tsx`, `components/himiko/chat/{index,message,markdown,composer,sidebar,model-picker,voice-mode,dialogs}.tsx`, `INFORME_RENOVACION.md`.
Modificados: `app/{layout.tsx,globals.css}`, `components/himiko/{app-shell,settings,screens}.ts(x)`, `scripts/patch_android_manifest.py`, `crates/database/src/lib.rs`, `crates/himiko-server/src/lib.rs`, `docs/LIMITACIONES.md`.
Eliminados: `components/himiko/chat.tsx` (sustituido por `chat/`), `home-dashboard.tsx`, `components/ui/button.tsx`.

## 4. Cómo continuar

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
pnpm install --frozen-lockfile && pnpm exec tsc --noEmit && pnpm build
git push origin android-apk-build      # lanza el workflow y genera el APK Debug ARM64
```
Si algo falla, envíame la salida completa (o el artifact `himiko-diagnostico`). Cuando el APK compile e instale, **lo primero que hay que mirar en el teléfono**: que el chat responda en directo, que «Escuchar» lea una respuesta, y si el botón del micrófono está activo o atenuado. Con ese dato decidimos el puente nativo de dictado.

## 5. Instrucciones sencillas para el usuario final

1. Abre HIMIKO. Pulsa **Conectar un proveedor** (o el menú ☰ → *Conexiones y modelos*).
2. Elige un proveedor, pega tu clave API y pulsa **Guardar**, luego **Probar** y **Buscar modelos**. (Ollama no necesita clave.)
3. Vuelve al chat y escribe. El selector de arriba permite cambiar de modelo; «Automático» elige por ti.
4. Bajo cada respuesta: copiar, **Escuchar**, regenerar. Sobre tus mensajes: **Editar**.
5. El menú ☰ guarda tu historial, y ahí están **Herramientas** y **Ajustes** (tema y voz).
