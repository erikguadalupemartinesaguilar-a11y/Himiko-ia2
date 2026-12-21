#!/usr/bin/env python3
"""Inyecta el puente nativo de voz (Kotlin) y el manejo del botón Atrás en el
proyecto Android generado por `tauri android init`.

- Copia `scripts/android/HimikoVoiceBridge.kt` al paquete de MainActivity,
  sustituyendo `__PACKAGE__` por el `package` real.
- Parchea `MainActivity.kt` (idempotente): registra `HimikoAndroid` como
  JavascriptInterface y añade un OnBackPressedCallback que pregunta a la web
  con `window.__HIMIKO_HANDLE_BACK__()`. Si la web responde 'handled' se
  consume; si responde 'exit' se deja salir de la app.

Uso: python3 scripts/patch_android_bridge.py [src-tauri/gen/android/app/src/main]
"""
import pathlib
import re
import sys

root = pathlib.Path(
    sys.argv[1] if len(sys.argv) > 1 else "src-tauri/gen/android/app/src/main"
)
template = pathlib.Path(__file__).resolve().parent / "android" / "HimikoVoiceBridge.kt"
if not template.is_file():
    sys.exit(f"::error::No existe la plantilla {template}")

java_dir = root / "java"
if not java_dir.is_dir():
    java_dir = root / "kotlin"
if not java_dir.is_dir():
    sys.exit(
        f"::error::No se encontró el directorio de fuentes Kotlin/Java bajo {root}: ¿falló `tauri android init`?"
    )

main_activity = next(java_dir.rglob("MainActivity.kt"), None)
if main_activity is None:
    sys.exit(
        f"::error::No se encontró MainActivity.kt bajo {java_dir}: la plantilla de Tauri cambió."
    )

source = main_activity.read_text(encoding="utf-8-sig")
pkg_match = re.search(r"^package\s+([\w.]+)", source, re.M)
if not pkg_match:
    sys.exit("::error::MainActivity.kt no declara un package.")
package = pkg_match.group(1)

# 1) Copiar el puente Kotlin en el mismo paquete que MainActivity.
bridge_path = main_activity.parent / "HimikoVoiceBridge.kt"
bridge_src = template.read_text(encoding="utf-8-sig").replace("__PACKAGE__", package)
if not bridge_path.is_file() or bridge_path.read_text(encoding="utf-8") != bridge_src:
    bridge_path.write_text(bridge_src, encoding="utf-8")

# 2) Parchear MainActivity (idempotente).
if "HimikoVoiceBridge" in source and "__HIMIKO_HANDLE_BACK__" in source:
    print(f"MainActivity ya contiene el puente de voz y el botón Atrás ({main_activity}).")
    print(f"HimikoVoiceBridge.kt actualizado en {bridge_path}.")
    sys.exit(0)

imports = [
    "import android.webkit.WebView",
    "import androidx.activity.OnBackPressedCallback",
]
for imp in imports:
    if imp not in source:
        source, n = re.subn(
            r"^(package\s+[\w.]+\s*\n)",
            "\\1\n" + imp + "\n",
            source,
            count=1,
            flags=re.M,
        )
        if n != 1:
            sys.exit("::error::No se pudo insertar imports en MainActivity.kt.")

class_re = re.compile(r"class\s+MainActivity\s*:\s*TauriActivity\(\)\s*\{")
m = class_re.search(source)
if not m:
    sys.exit(
        "::error::No se encontró `class MainActivity : TauriActivity() {` en MainActivity.kt "
        "(la plantilla de Tauri cambió)."
    )

body = '''
    private lateinit var himikoVoiceBridge: HimikoVoiceBridge

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        himikoVoiceBridge = HimikoVoiceBridge(this, webView)
        webView.addJavascriptInterface(himikoVoiceBridge, "HimikoAndroid")
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                webView.evaluateJavascript(
                    "window.__HIMIKO_HANDLE_BACK__ ? window.__HIMIKO_HANDLE_BACK__() : 'exit'"
                ) { result ->
                    val value = result?.trim()?.trim('"')
                    if (value != "handled") {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                    }
                }
            }
        })
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (::himikoVoiceBridge.isInitialized) {
            himikoVoiceBridge.onPermissionResult(requestCode, grantResults)
        }
    }
'''

source = source[: m.end()] + body + source[m.end():]
main_activity.write_text(source, encoding="utf-8")

final = main_activity.read_text(encoding="utf-8")
assert "HimikoVoiceBridge" in final
assert "addJavascriptInterface(himikoVoiceBridge, \"HimikoAndroid\")" in final
assert "__HIMIKO_HANDLE_BACK__" in final
assert "onRequestPermissionsResult" in final
print(f"Puente de voz y botón Atrás inyectados en {main_activity} (paquete {package}).")
