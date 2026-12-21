# HIMIKO IA

Aplicación Android nativa (Tauri 2) con núcleo Rust embebido (`crates/*`, API local en `127.0.0.1:8787`) e interfaz Next.js (14 pantallas).

Documentación: `docs/INSTALACION.md`, `docs/INFORME.md`, `docs/LIMITACIONES.md`.

## Instalar dependencias

Requisitos: Node 22, pnpm, Rust estable, JDK 21, Android SDK (plataforma `platforms;android-37.0`, con enlace `platforms/android-37` si Gradle busca `compileSdk = 37`) + NDK 29.0.14206865.

```bash
pnpm install
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
cargo test --workspace
```

## Abrir / ejecutar en desarrollo

```bash
pnpm dev
```

## Compilar el APK

La forma recomendada es GitHub Actions: `docs/GITHUB_ACTIONS.md`.

En local (Linux/macOS con Android SDK y NDK instalados):

```bash
export NDK_HOME=$ANDROID_HOME/ndk/29.0.14206865 ANDROID_NDK_HOME=$NDK_HOME
[ -e "$ANDROID_HOME/platforms/android-37" ] || ln -s android-37.0 "$ANDROID_HOME/platforms/android-37"
pnpm tauri android init --ci
python3 scripts/patch_android_manifest.py      # permite tráfico solo hacia 127.0.0.1
python3 scripts/patch_android_bridge.py        # voz nativa y botón Atrás en MainActivity
pnpm tauri android build --apk --debug --target aarch64
```
