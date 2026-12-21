//! Detección de proyectos Android y generación de workflows de GitHub Actions.
//! Local no hay Android SDK: toda compilación se delega a Actions y un APK solo existe si hay artefacto real.
use file_manager::Sandbox;

#[derive(Debug, PartialEq, Eq)]
pub struct AndroidProject {
    pub has_gradle_wrapper: bool,
    pub kotlin_dsl: bool,
    pub modules: Vec<String>,
}

pub fn detect(sb: &Sandbox) -> Option<AndroidProject> {
    let settings = sb
        .read("settings.gradle.kts")
        .ok()
        .map(|s| (true, s))
        .or_else(|| sb.read("settings.gradle").ok().map(|s| (false, s)))?;
    let modules: Vec<String> = ["app"]
        .iter()
        .filter(|m| {
            sb.read(&format!("{m}/build.gradle.kts")).is_ok()
                || sb.read(&format!("{m}/build.gradle")).is_ok()
        })
        .map(|s| s.to_string())
        .collect();
    if modules.is_empty() && !settings.1.contains("include") {
        return None;
    }
    Some(AndroidProject {
        has_gradle_wrapper: sb.read("gradlew").is_ok(),
        kotlin_dsl: settings.0,
        modules,
    })
}

#[derive(Debug, Clone)]
pub struct WorkflowOptions {
    pub release: bool,
    pub run_tests: bool,
    pub rust_android: bool,
    pub rust_targets: Vec<String>,
}

impl Default for WorkflowOptions {
    fn default() -> Self {
        Self {
            release: false,
            run_tests: true,
            rust_android: false,
            rust_targets: vec!["aarch64-linux-android".into()],
        }
    }
}

/// Genera el YAML. Las credenciales de firma solo se referencian como `secrets.*`; nunca se incrustan.
pub fn generate_workflow(o: &WorkflowOptions) -> String {
    let task = if o.release {
        "assembleRelease"
    } else {
        "assembleDebug"
    };
    let mut y = String::from("name: Android Build\non:\n  workflow_dispatch:\n  push:\n    branches: [main]\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-java@v4\n        with:\n          distribution: temurin\n          java-version: 17\n      - uses: android-actions/setup-android@v3\n");
    if o.rust_android {
        y.push_str(&format!("      - uses: dtolnay/rust-toolchain@stable\n        with:\n          targets: {}\n      - uses: Swatinem/rust-cache@v2\n      - run: cargo install cargo-ndk\n", o.rust_targets.join(",")));
        if o.run_tests {
            y.push_str("      - run: cargo test --workspace\n");
        }
    }
    y.push_str("      - uses: gradle/actions/setup-gradle@v4\n");
    // Un ZIP o ciertos checkouts no conservan el bit de ejecución de `gradlew`.
    y.push_str("      - run: chmod +x gradlew\n");
    if o.run_tests {
        y.push_str("      - run: ./gradlew test\n");
    }
    if o.release {
        y.push_str("      - name: Preparar firma\n        run: echo \"$KEYSTORE_BASE64\" | base64 -d > \"$RUNNER_TEMP/release.jks\"\n        env:\n          KEYSTORE_BASE64: ${{ secrets.KEYSTORE_BASE64 }}\n");
        y.push_str(&format!("      - run: ./gradlew {task}\n        env:\n          KEYSTORE_PATH: ${{{{ runner.temp }}}}/release.jks\n          KEYSTORE_PASSWORD: ${{{{ secrets.KEYSTORE_PASSWORD }}}}\n          KEY_ALIAS: ${{{{ secrets.KEY_ALIAS }}}}\n          KEY_PASSWORD: ${{{{ secrets.KEY_PASSWORD }}}}\n"));
    } else {
        y.push_str(&format!("      - run: ./gradlew {task}\n"));
    }
    y.push_str("      - uses: actions/upload-artifact@v4\n        with:\n          name: apk\n          path: '**/build/outputs/apk/**/*.apk'\n          if-no-files-found: error\n");
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_workflow_has_no_secrets() {
        let y = generate_workflow(&WorkflowOptions::default());
        assert!(
            y.contains("assembleDebug") && y.contains("upload-artifact") && !y.contains("secrets.")
        );
        assert!(
            y.contains("if-no-files-found: error"),
            "sin artefacto real el job debe fallar"
        );
    }

    #[test]
    fn release_workflow_references_secrets_only() {
        let y = generate_workflow(&WorkflowOptions {
            release: true,
            ..Default::default()
        });
        assert!(y.contains("secrets.KEYSTORE_BASE64") && y.contains("assembleRelease"));
    }

    #[test]
    fn gradlew_is_made_executable_before_use() {
        let y = generate_workflow(&WorkflowOptions::default());
        let chmod = y.find("chmod +x gradlew").unwrap();
        assert!(chmod < y.find("./gradlew ").unwrap());
    }

    #[test]
    fn rust_targets_included() {
        let y = generate_workflow(&WorkflowOptions {
            rust_android: true,
            ..Default::default()
        });
        assert!(y.contains("targets: aarch64-linux-android") && y.contains("cargo test"));
    }

    #[test]
    fn detects_android_project() {
        let d = tempfile::tempdir().unwrap();
        let s = Sandbox::new(d.path()).unwrap();
        assert!(detect(&s).is_none());
        s.write("settings.gradle.kts", "include(\":app\")").unwrap();
        s.write("app/build.gradle.kts", "").unwrap();
        let p = detect(&s).unwrap();
        assert!(p.kotlin_dsl && !p.has_gradle_wrapper && p.modules == vec!["app"]);
    }
}
