//! Puente con Android Keystore para proteger la clave maestra.
//! En Android la clave maestra se cifra con una clave AES-256-GCM que vive dentro del Keystore del
//! sistema (hardware-backed cuando el dispositivo lo permite) y que nunca sale de él.
//! En sistemas no-Android es un passthrough: no hay Keystore y el archivo queda protegido solo por
//! permisos 0600.
use himiko_core::{HimikoError, Result};

pub const ALIAS: &str = "himiko-master-v1";

/// Cifra la clave maestra con el Keystore (Android) o la devuelve tal cual (resto de sistemas).
/// El resultado es lo que se guarda en `master.key`.
pub fn protect_master_key(raw_key: [u8; 32]) -> Result<Vec<u8>> {
    #[cfg(not(target_os = "android"))]
    {
        Ok(raw_key.to_vec())
    }
    #[cfg(target_os = "android")]
    {
        android::wrap(&raw_key)
    }
}

/// Descifra la clave maestra usando el Keystore (Android) o la devuelve tal cual (resto).
pub fn unprotect_master_key(protected: &[u8]) -> Result<[u8; 32]> {
    #[cfg(not(target_os = "android"))]
    {
        protected
            .try_into()
            .map_err(|_| HimikoError::Security("clave maestra corrupta".into()))
    }
    #[cfg(target_os = "android")]
    {
        let raw = android::unwrap(protected)?;
        raw.try_into()
            .map_err(|_| HimikoError::Security("clave maestra descifrada inválida".into()))
    }
}

#[cfg(target_os = "android")]
mod android {
    //! JNI hacia `java.security.KeyStore` + `javax.crypto.Cipher` (AES/GCM/NoPadding).
    //! Formato del blob protegido: `IV (12 bytes) || texto cifrado + etiqueta GCM (16 bytes)`.
    //! Requiere que el contexto Android esté inicializado (`ndk_context`), algo que Tauri hace al
    //! arrancar la actividad; nunca se llama antes de `run()`.
    use super::*;
    use jni::errors::Error as JniError;
    use jni::objects::{JByteArray, JObject, JObjectArray, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::OnceLock;

    const PROVIDER: &str = "AndroidKeyStore";
    const TRANSFORM: &str = "AES/GCM/NoPadding";
    const IV_LEN: usize = 12;
    const TAG_LEN: usize = 16;
    const TAG_BITS: i32 = 128;
    const MODE_ENCRYPT: i32 = 1;
    const MODE_DECRYPT: i32 = 2;
    /// `KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT`
    const PURPOSES: i32 = 1 | 2;

    static JVM: OnceLock<JavaVM> = OnceLock::new();

    fn sec(msg: impl std::fmt::Display) -> HimikoError {
        HimikoError::Security(format!("Android Keystore: {msg}"))
    }

    fn jvm() -> Result<&'static JavaVM> {
        if let Some(vm) = JVM.get() {
            return Ok(vm);
        }
        let ctx = ndk_context::android_context();
        if ctx.vm().is_null() {
            return Err(sec("contexto Android no inicializado"));
        }
        // SAFETY: `ctx.vm()` es el puntero JavaVM* que Android entrega a la app y vive todo el proceso.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(sec)?;
        Ok(JVM.get_or_init(|| vm))
    }

    /// Ejecuta `f` con un entorno JNI del hilo actual. Si Java lanza una excepción se limpia
    /// (para no dejar el hilo con una excepción pendiente) y se devuelve como error.
    fn with_env<T>(f: impl FnOnce(&mut JNIEnv) -> std::result::Result<T, JniError>) -> Result<T> {
        let mut env = jvm()?.attach_current_thread().map_err(sec)?;
        let out = env.with_local_frame(32, |env| f(env));
        out.map_err(|e| {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            sec(e)
        })
    }

    fn string_array<'l>(
        env: &mut JNIEnv<'l>,
        value: &str,
    ) -> std::result::Result<JObjectArray<'l>, JniError> {
        let s = env.new_string(value)?;
        let arr = env.new_object_array(1, "java/lang/String", JObject::null())?;
        env.set_object_array_element(&arr, 0, s)?;
        Ok(arr)
    }

    /// Devuelve la clave AES del Keystore, creándola la primera vez.
    fn secret_key<'l>(env: &mut JNIEnv<'l>) -> std::result::Result<JObject<'l>, JniError> {
        let provider = env.new_string(PROVIDER)?;
        let ks = env
            .call_static_method(
                "java/security/KeyStore",
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyStore;",
                &[JValue::Object(&provider)],
            )?
            .l()?;
        env.call_method(
            &ks,
            "load",
            "(Ljava/security/KeyStore$LoadStoreParameter;)V",
            &[JValue::Object(&JObject::null())],
        )?;
        let alias = env.new_string(ALIAS)?;
        let exists = env
            .call_method(
                &ks,
                "containsAlias",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&alias)],
            )?
            .z()?;
        if !exists {
            let aes = env.new_string("AES")?;
            let kg = env
                .call_static_method(
                    "javax/crypto/KeyGenerator",
                    "getInstance",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
                    &[JValue::Object(&aes), JValue::Object(&provider)],
                )?
                .l()?;
            let builder = env.new_object(
                "android/security/keystore/KeyGenParameterSpec$Builder",
                "(Ljava/lang/String;I)V",
                &[JValue::Object(&alias), JValue::Int(PURPOSES)],
            )?;
            const B: &str = "Landroid/security/keystore/KeyGenParameterSpec$Builder;";
            let blocks = string_array(env, "GCM")?;
            let builder = env
                .call_method(
                    &builder,
                    "setBlockModes",
                    format!("([Ljava/lang/String;){B}"),
                    &[JValue::Object(&blocks)],
                )?
                .l()?;
            let paddings = string_array(env, "NoPadding")?;
            let builder = env
                .call_method(
                    &builder,
                    "setEncryptionPaddings",
                    format!("([Ljava/lang/String;){B}"),
                    &[JValue::Object(&paddings)],
                )?
                .l()?;
            let builder = env
                .call_method(
                    &builder,
                    "setKeySize",
                    format!("(I){B}"),
                    &[JValue::Int(256)],
                )?
                .l()?;
            let spec = env
                .call_method(
                    &builder,
                    "build",
                    "()Landroid/security/keystore/KeyGenParameterSpec;",
                    &[],
                )?
                .l()?;
            env.call_method(
                &kg,
                "init",
                "(Ljava/security/spec/AlgorithmParameterSpec;)V",
                &[JValue::Object(&spec)],
            )?;
            env.call_method(&kg, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?;
        }
        env.call_method(
            &ks,
            "getKey",
            "(Ljava/lang/String;[C)Ljava/security/Key;",
            &[JValue::Object(&alias), JValue::Object(&JObject::null())],
        )?
        .l()
    }

    fn new_cipher<'l>(env: &mut JNIEnv<'l>) -> std::result::Result<JObject<'l>, JniError> {
        let t = env.new_string(TRANSFORM)?;
        env.call_static_method(
            "javax/crypto/Cipher",
            "getInstance",
            "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
            &[JValue::Object(&t)],
        )?
        .l()
    }

    fn do_final(
        env: &mut JNIEnv,
        cipher: &JObject,
        input: &[u8],
    ) -> std::result::Result<Vec<u8>, JniError> {
        let input = env.byte_array_from_slice(input)?;
        let out = env
            .call_method(cipher, "doFinal", "([B)[B", &[JValue::Object(&input)])?
            .l()?;
        env.convert_byte_array(JByteArray::from(out))
    }

    pub fn wrap(data: &[u8]) -> Result<Vec<u8>> {
        with_env(|env| {
            let key = secret_key(env)?;
            let cipher = new_cipher(env)?;
            env.call_method(
                &cipher,
                "init",
                "(ILjava/security/Key;)V",
                &[JValue::Int(MODE_ENCRYPT), JValue::Object(&key)],
            )?;
            let iv = env.call_method(&cipher, "getIV", "()[B", &[])?.l()?;
            let mut blob = env.convert_byte_array(JByteArray::from(iv))?;
            blob.extend(do_final(env, &cipher, data)?);
            Ok(blob)
        })
    }

    pub fn unwrap(blob: &[u8]) -> Result<Vec<u8>> {
        if blob.len() < IV_LEN + TAG_LEN {
            return Err(sec("blob protegido corrupto"));
        }
        let (iv, ct) = blob.split_at(IV_LEN);
        with_env(|env| {
            let key = secret_key(env)?;
            let cipher = new_cipher(env)?;
            let iv = env.byte_array_from_slice(iv)?;
            let spec = env.new_object(
                "javax/crypto/spec/GCMParameterSpec",
                "(I[B)V",
                &[JValue::Int(TAG_BITS), JValue::Object(&iv)],
            )?;
            env.call_method(
                &cipher,
                "init",
                "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
                &[
                    JValue::Int(MODE_DECRYPT),
                    JValue::Object(&key),
                    JValue::Object(&spec),
                ],
            )?;
            do_final(env, &cipher, ct)
        })
    }
}
