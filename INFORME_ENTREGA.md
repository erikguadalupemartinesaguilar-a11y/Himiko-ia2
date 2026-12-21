# HIMIKO AI HUB — informe de esta entrega

## Resultados REALES de las pruebas (ejecutadas en este entorno, Rust 1.100.1, Node 22, pnpm 12.3.4)

| Comprobación | Resultado |
|---|---|
| `cargo fmt --all -- --check` | Fallaba en 3 archivos (`git-engine/remote.rs`, `himiko-server/remote.rs`, `himiko-server/main.rs`). Corregido con `cargo fmt --all`; ahora **pasa** |
| `cargo clippy --workspace --all-targets -- -D warnings` | **Pasa**, 0 avisos |
| `cargo test --workspace --locked` | **Pasa**, 0 fallos (1 prueba marcada `ignored` en el código original) |
| `pnpm install --frozen-lockfile` | **Pasa** (también tras regenerar el lockfile) |
| `pnpm exec tsc --noEmit` | **Pasa**, con tipos reales de React/SWR/lucide |
| `pnpm build` | **Pasa** (Next.js 16.4.6, exportación estática) |
| Compilación Android / APK | **NO ejecutada** |

## Qué NO pude comprobar
- **Compilación Android y APK:** `dl.google.com` no es accesible desde este entorno, así que no hay SDK ni NDK. No hay APK en esta entrega. Eso lo hace el workflow en GitHub Actions.
- **El valor `android-37.0`:** lo dejé tal como pediste, pero no pude confirmar que `sdkmanager` lo reconozca. Si el paso «Instalar SDK de Android y NDK» falla, el log lista las plataformas disponibles.
- **Proveedores de IA con claves reales** y **toda la app en un teléfono**.

## Cambios de esta entrega
- `cargo fmt` aplicado (3 archivos).
- `.github/workflows/android.yml`: rama `main`; `NDK_VERSION 27.3.13750724`; `ANDROID_PLATFORM android-37.0`; `android-actions/setup-android@v4.0.4`; `JAVA_VERSION 21` y `ANDROID_API 24` se mantienen. La comprobación de `compileSdk` ahora normaliza `37.0` → `37` (la plantilla de Tauri escribe `compileSdk = 37`), para que no falle por un `.0`.
- Dependencias sin ningún uso eliminadas: `@vercel/analytics`, `@base-ui/react`, `class-variance-authority`. `pnpm-lock.yaml` regenerado y verificado con `--frozen-lockfile`.

## Pendiente (honesto)
1. **Dictado por voz nativo en Android.** Sigue sin existir el puente Kotlin (`SpeechRecognizer`). Hoy el micrófono depende de `SpeechRecognition` del WebView, que normalmente no existe en Android. La lectura en voz alta (`speechSynthesis`) sí está implementada. No lo escribí a ciegas porque Kotlin sin compilar puede romper el APK.
2. Adjuntos de imagen/PDF/Office (solo texto).
3. Tamaño del APK (40–80 MB): imposible medirlo sin APK.
4. Rediseño de las 10 pantallas de Herramientas (conservadas, funcionales).

## Cómo obtener el APK
1. Sube el proyecto a GitHub en la rama `main`.
2. Pestaña **Actions → Android APK** (se lanza solo al hacer push a `main`).
3. Descarga el artifact `himiko-ai-hub-debug-apk`. Si falla, descarga `himiko-diagnostico`.
4. En el teléfono: activa «instalar apps de origen desconocido», copia `himiko-ai-hub-debug.apk` y ábrelo.
