# Obtener el APK con GitHub Actions

> Estado: el workflow **no se ha ejecutado todavía**. Hasta que una ejecución termine en verde y el APK se
> instale en un teléfono, no hay garantía de que funcione.

## 1. Subir el proyecto a GitHub
1. Crea un repositorio vacío en https://github.com/new (puede ser privado; no marques README ni .gitignore).
2. Descomprime `HIMIKO_AI_HUB_corregido.zip` y, dentro de la carpeta, ejecuta (PowerShell, bash o similar):
   ```
   git init -b main
   git add -A
   git commit -m "HIMIKO AI HUB"
   git remote add origin https://github.com/TU_USUARIO/TU_REPOSITORIO.git
   git push -u origin main
   ```
   Si Git pide iniciar sesión, usa el navegador o un *Personal Access Token*.
3. Comprueba en GitHub que existen `.github/workflows/android.yml`, `src-tauri/Cargo.lock` y `pnpm-lock.yaml`.
   No subas el proyecto arrastrando archivos en la web: las carpetas que empiezan por punto (`.github`) suelen perderse.

## 2. Ejecutar el workflow
- Al hacer `git push` a la rama `main` se ejecuta solo (el workflow no se dispara con otras ramas).
- A mano: pestaña **Actions** → **Android APK** (a la izquierda) → **Run workflow** → rama `main` → **Run workflow**.
  Deja `release` sin marcar (ese modo necesita Secrets de firma).
- Si no aparece el botón: el archivo debe estar en la rama por defecto y las Actions deben estar habilitadas
  (Settings → Actions → General → *Allow all actions*).

## 3. Descargar el APK
1. Abre la ejecución terminada en verde (el primer build tarda unos 30-60 min; los siguientes menos por la caché).
2. Al final de la página, en **Artifacts**, descarga `himiko-ai-hub-debug-apk` (un ZIP con `himiko-ai-hub-debug.apk`).
3. Cópialo al teléfono, permite instalar desde «orígenes desconocidos» e instálalo.
4. Si algo falla en el teléfono, conecta `adb logcat` y busca `HIMIKO`.

## 4. Si el workflow falla
Abre la ejecución: el **Resumen** (Summary) indica en qué etapa falló y qué registro mirar. Descarga el artifact
`himiko-diagnostico` (todos los registros). Etapas, en orden:
| Etapa | Qué significa si falla |
|---|---|
| Comprobar que el repositorio contiene todo | Falta un archivo en el repositorio (el log dice cuál) |
| Instalar SDK y NDK | Nombre de plataforma/NDK no disponible; el log lista los disponibles |
| Pruebas del núcleo Rust | Fallo de pruebas en Linux |
| Compilar el núcleo Rust para Android ARM64 | Dependencia nativa (SQLite, libgit2, **OpenSSL**, ring) no compila con el NDK |
| tauri android init / versiones de la plantilla | Tauri cambió la plantilla (SDK/Gradle distinto) |
| Compilar APK de depuración | Error de Gradle/Kotlin/Rust dentro de Tauri |
| Verificar el APK | El APK no contiene el núcleo Rust o el paquete es incorrecto |

Pega aquí el texto del error de la etapa que falló y se corrige.

## Costes y secretos
- Repositorio privado: Actions consume minutos del plan gratuito (2000 min/mes en Linux); un build completo gasta ~30-60.
- El APK de depuración **no usa ningún Secret**. Solo el modo `release` lee `KEYSTORE_BASE64`, `KEYSTORE_PASSWORD`,
  `KEY_ALIAS` y `KEY_PASSWORD`, y únicamente cuando lo lanzas a mano con `release` marcado.
