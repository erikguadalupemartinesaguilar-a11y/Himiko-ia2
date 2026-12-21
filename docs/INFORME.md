# Informe de estado

## Cambios de esta revisión
1. **git-engine**: corregidos los dos errores de `remote.rs` (`Cred` envuelto en `Ok` y `find_object` sin `Some(ObjectType)`).
2. **Git HTTPS real**: `git2` estaba sin TLS (`no TLS stream available` al clonar de GitHub). Activada la feature `https`; en Android se compila OpenSSL incluido. Verificado con un clon real desde GitHub.
3. **Android Keystore**: el puente era un esqueleto que devolvía la clave sin cifrar y nunca se llamaba. Implementado con JNI (AES-256-GCM en `AndroidKeyStore`) y conectado a `master.key` (formato `v2:`, migración automática del formato antiguo).
4. **Seguridad de la API local**: tenía CORS abierto (`*`) y ninguna autenticación; en Android cualquier app podía usar `127.0.0.1:8787`. Ahora hay token aleatorio por arranque (`x-himiko-token`) inyectado en la WebView y CORS limitado a la interfaz de la app.
5. **Tauri**: la ventana se crea por código para inyectar el token; `src-tauri` compila y pasa Clippy en Linux.
6. **Interfaz**: `lib/api.ts` envía el token; exportar/importar ZIP ya no llama a la API sin él.
7. Workflows: variables del NDK para OpenSSL, comprobación del código Android y `tsc` en CI. Documentación nueva: `docs/APK_PRODUCCION.md`.

## Verificación ejecutada
| Comprobación | Resultado |
|---|---|
| `cargo fmt --all --check` (workspace y `src-tauri`) | OK |
| `cargo clippy --workspace --all-targets -D warnings` | OK |
| `cargo test --workspace` | OK (72 pruebas, 0 fallos) |
| `cargo test -p git-engine -- --include-ignored` (clon HTTPS real) | OK |
| `cargo check/clippy -p security --target aarch64-linux-android` | OK (solo tipos) |
| `cargo check/clippy` de `src-tauri` (Linux) | OK |
| `tsc --noEmit` y `next build` (exportación estática) | OK |
| Servidor arrancado de verdad + peticiones HTTP | OK |

## Sin verificar
Ver `docs/LIMITACIONES.md`: no se compiló ni instaló ningún APK, no se probó en emulador ni dispositivo, y no hay pruebas contra proveedores de IA ni GitHub con credenciales reales.
