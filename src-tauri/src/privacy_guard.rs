//! Privacy boundaries shared by process launch and WebView setup.
use std::{ffi::OsString, path::Path, process::Command};

/// Use Tauri's supported proxy setting, preserving Wry's default arguments.
/// WebView2 implicitly bypasses loopback and *.localhost for IPC and playback.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn configure_windows_webview_proxy(config: &mut tauri::Config) {
    let proxy: tauri::Url = "http://127.0.0.1:9".parse().expect("static loopback URL");
    for window in &mut config.app.windows {
        window.proxy_url = Some(proxy.clone());
    }
}

pub(crate) fn development_override<T>(debug: bool, read: impl FnOnce() -> Option<T>) -> Option<T> {
    if debug {
        read()
    } else {
        None
    }
}

/// Suppress proxy-aware downloads. This is defense in depth, not an OS sandbox.
pub(crate) fn apply_no_network_env(cmd: &mut Command) {
    for key in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        cmd.env(key, "http://127.0.0.1:9");
    }
    for key in ["NO_PROXY", "no_proxy"] {
        cmd.env_remove(key);
    }
}

pub(crate) fn validate_local_model(path: &Path) -> Result<(), String> {
    if path.is_absolute() && path.is_file() {
        Ok(())
    } else {
        Err("モデルを読み込めません。設定画面でモデルの準備を確認してください（ローカルの絶対パスにある通常ファイルが必要です）。".into())
    }
}

pub(crate) fn output_error(
    label: &str,
    exit: Option<i32>,
    stdout_len: usize,
    stderr_len: usize,
) -> String {
    format!("{label}。モデルの準備と音声ファイルを確認して、もう一度実行してください（終了コード: {exit:?}、出力: {stdout_len} バイト、診断出力: {stderr_len} バイト）。")
}

pub(crate) fn curl_download_args(url: &str, destination: &Path, resume: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-q",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "-fL",
        "--retry",
        "3",
        "--retry-delay",
        "5",
        "--silent",
        "--show-error",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if resume {
        args.extend(["-C".into(), "-".into()]);
    }
    args.extend(["-o".into(), destination.into(), url.into()]);
    args
}

pub(crate) fn windows_system_tool(relative: &str, fallback: &str) -> OsString {
    std::env::var_os("SystemRoot")
        .map(|root| Path::new(&root).join("System32").join(relative))
        .filter(|path| path.is_absolute() && path.is_file())
        .map(|path| path.into_os_string())
        .unwrap_or_else(|| fallback.into())
}

pub(crate) fn navigation_allowed(url: &tauri::Url, debug: bool) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match (url.scheme(), url.host_str(), url.port()) {
        ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None) => {
            true
        }
        ("http", Some("127.0.0.1"), Some(4200 | 4203)) => debug,
        _ => false,
    }
}

#[cfg(any(test, target_os = "linux"))]
pub(crate) fn audio_only_permission(audio: bool, video: bool) -> bool {
    audio && !video
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_windows_receive_the_local_proxy_without_replacing_browser_arguments() {
        for source in [
            include_str!("../tauri.conf.json"),
            include_str!("../../tauri.dev.windows.override.json"),
            include_str!("../../tauri.editor.windows.override.json"),
        ] {
            let mut config: tauri::Config = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
            let overlay: serde_json::Value = serde_json::from_str(source).unwrap();
            // Tauri replaces the complete windows array when applying overrides.
            config.app.windows = serde_json::from_value(overlay["app"]["windows"].clone()).unwrap();
            assert!(!config.app.windows.is_empty());
            let before: Vec<_> = config.app.windows.iter().map(|w| w.additional_browser_args.clone()).collect();
            configure_windows_webview_proxy(&mut config);
            for (window, arguments) in config.app.windows.iter().zip(before) {
                assert_eq!(window.proxy_url.as_ref().unwrap().as_str(), "http://127.0.0.1:9/");
                assert_eq!(window.additional_browser_args, arguments);
                assert!(arguments.is_none(), "preserve Wry's three default disable-features");
            }
        }
    }

    #[test]
    fn release_does_not_even_read_development_overrides() {
        assert_eq!(
            development_override(false, || -> Option<()> { panic!("read in release") }),
            None
        );
        assert_eq!(
            development_override(true, || Some("override")),
            Some("override")
        );
    }

    #[test]
    fn process_environment_overrides_inherited_proxy_and_bypass() {
        let mut cmd = Command::new("unused");
        cmd.env("HTTPS_PROXY", "https://example.invalid")
            .env("NO_PROXY", "*");
        apply_no_network_env(&mut cmd);
        let entries: Vec<_> = cmd.get_envs().collect();
        for key in ["http_proxy", "https_proxy", "all_proxy"] {
            assert!(entries
                .iter()
                .any(|(k, v)| k.to_string_lossy().eq_ignore_ascii_case(key)
                    && *v == Some(std::ffi::OsStr::new("http://127.0.0.1:9"))));
        }
        assert!(entries
            .iter()
            .filter(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("no_proxy"))
            .all(|(_, v)| v.is_none()));
        let mut download = Command::new("curl");
        download.args(curl_download_args(
            "https://example.invalid/model",
            Path::new("model.part"),
            true,
        ));
        assert_eq!(download.get_envs().count(), 0);
    }

    #[test]
    fn models_must_be_absolute_existing_regular_files() {
        for path in [
            "Cargo.toml",
            "relative.gguf",
            "nvidia/Nemotron-3-Diarization",
        ] {
            assert!(validate_local_model(Path::new(path)).is_err());
        }
        let dir = std::env::current_dir().unwrap();
        assert!(validate_local_model(&dir).is_err());
        assert!(validate_local_model(&dir.join("nonexistent-privacy-test.gguf")).is_err());
        assert!(validate_local_model(&std::env::current_exe().unwrap()).is_ok());
    }

    #[test]
    fn downloads_disable_user_config_and_non_https_redirects() {
        for resume in [false, true] {
            let args = curl_download_args(
                "https://example.invalid/model",
                Path::new("model.part"),
                resume,
            );
            assert_eq!(args[0], "-q");
            for flag in ["--proto", "--proto-redir"] {
                let i = args.iter().position(|arg| arg == flag).unwrap();
                assert_eq!(args[i + 1], "=https");
            }
            assert_eq!(args.iter().any(|arg| arg == "-C"), resume);
        }
    }

    #[test]
    #[ignore = "requires the system curl executable; explicit integration check"]
    fn nemo_style_curl_inherits_blocking_proxy() {
        let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        apply_no_network_env(&mut cmd);
        // Match the downloader in fixed NeMo app/model_store.cpp, including no -q.
        cmd.args([
            "--fail",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--retry",
            "3",
            "--retry-delay",
            "1",
            "--connect-timeout",
            "20",
            "--speed-limit",
            "1024",
            "--speed-time",
            "30",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--silent",
            "--show-error",
            "https://huggingface.co",
        ]);
        let output = cmd.output().expect("system curl required");
        assert_eq!(output.status.code(), Some(7));
        assert!(String::from_utf8_lossy(&output.stderr).contains("127.0.0.1"));
    }

    #[test]
    fn navigation_checks_origin_and_build_mode() {
        for debug in [false, true] {
            for url in [
                "tauri://localhost/index.html",
                "http://tauri.localhost/",
                "https://tauri.localhost/",
            ] {
                assert!(navigation_allowed(&url.parse().unwrap(), debug));
            }
            for url in [
                "https://example.com/",
                "https://tauri.localhost.evil/",
                "http://tauri.localhost:8080/",
                "http://127.0.0.1:12345/audio",
                "file:///tmp/a",
                "http://user@tauri.localhost/",
                "https://127.0.0.1:4200/",
            ] {
                assert!(!navigation_allowed(&url.parse().unwrap(), debug));
            }
            for port in [4200, 4203] {
                assert_eq!(
                    navigation_allowed(
                        &format!("http://127.0.0.1:{port}/").parse().unwrap(),
                        debug
                    ),
                    debug
                );
            }
        }
    }

    #[test]
    fn camera_and_combined_requests_are_denied() {
        assert!(audio_only_permission(true, false));
        for (audio, video) in [(false, false), (false, true), (true, true)] {
            assert!(!audio_only_permission(audio, video));
        }
    }
}
