//! Project provider and model settings into a WSL Codex home.
//! Auth, MCP, projects and session databases stay owned by that environment.
use crate::error::AppError;
use crate::live::patch::toml::TomlDocPatch;
use crate::live::patch::LiveWriteError;
use crate::live::project::codex::{
    CodexConfigPatch, RouteAuth, RouteWrite, CATALOG_FILENAME, MODEL_CATALOG_JSON,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexWslSync {
    pub distribution: String,
    pub config_dir: String,
    #[serde(default)]
    pub proxy_host: String,
}
impl CodexWslSync {
    pub fn validate(&self) -> Result<(), AppError> {
        let distro = &self.distribution;
        if distro.is_empty()
            || distro.starts_with('-')
            || distro
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        {
            return Err(AppError::Message("Invalid WSL distribution name".into()));
        }
        let dir = &self.config_dir;
        if !dir.starts_with('/')
            || dir.starts_with("//")
            || dir == "/"
            || dir
                .chars()
                .any(|c| c.is_control() || matches!(c, '\\' | ':'))
            || dir
                .split('/')
                .skip(1)
                .any(|p| p.is_empty() || p == "." || p == "..")
        {
            return Err(AppError::Message(
                "WSL Codex home must be an absolute Linux directory without traversal".into(),
            ));
        }
        if !self.proxy_host.is_empty() && url::Host::parse(&self.proxy_host).is_err() {
            return Err(AppError::Message(
                "WSL proxy host must be a hostname or IP address without a port or URL scheme"
                    .into(),
            ));
        }
        Ok(())
    }
    pub fn windows_dir(&self) -> Result<PathBuf, AppError> {
        self.validate()?;
        Ok(PathBuf::from(format!(
            r"\\wsl.localhost\{}{}",
            self.distribution,
            self.config_dir.replace('/', r"\")
        )))
    }
}

pub fn configured() -> Result<Option<CodexWslSync>, AppError> {
    #[cfg(windows)]
    {
        let target = crate::settings::get_settings().codex_wsl_sync;
        if let Some(target) = &target {
            target.validate()?;
            if crate::config::is_wsl_path(&crate::codex_config::get_codex_config_dir()) {
                return Err(AppError::Message(
                    "WSL sync requires a Windows Codex configuration directory".into(),
                ));
            }
        }
        Ok(target)
    }
    #[cfg(not(windows))]
    {
        Ok(None)
    }
}

/// Start the selected distribution before Windows accesses its file share.
pub fn ensure_available(target: &CodexWslSync) -> Result<(), AppError> {
    target.validate()?;
    #[cfg(windows)]
    wsl(&["--distribution", &target.distribution, "--exec", "true"]).map_err(AppError::Message)?;
    Ok(())
}

/// Windows cannot apply Unix mode bits through fs::Permissions. Restrict WSL
/// temporary files before writing credentials into them.
#[cfg(windows)]
pub(crate) fn secure_private_file(path: &Path) -> Result<(), AppError> {
    use std::path::{Component, Prefix};
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Ok(());
    };
    let (server, distribution) = match prefix.kind() {
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => (server, share),
        _ => return Ok(()),
    };
    let server = server.to_string_lossy();
    if !server.eq_ignore_ascii_case("wsl.localhost") && !server.eq_ignore_ascii_case("wsl$") {
        return Ok(());
    }
    let distribution = distribution
        .to_str()
        .ok_or_else(|| AppError::Message("Invalid WSL distribution encoding".into()))?;
    let mut native = String::new();
    for component in components {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => {
                native.push('/');
                native.push_str(
                    name.to_str()
                        .ok_or_else(|| AppError::Message("Invalid WSL file encoding".into()))?,
                );
            }
            _ => return Err(AppError::Message("Invalid WSL private file path".into())),
        }
    }
    wsl(&[
        "--distribution",
        distribution,
        "--exec",
        "chmod",
        "600",
        "--",
        &native,
    ])
    .map_err(AppError::Message)?;
    Ok(())
}

pub struct WslConfigPatch {
    pub config: CodexConfigPatch,
    pub target: CodexWslSync,
    pub stamp: Option<RouteAuth>,
}
impl WslConfigPatch {
    pub fn new(
        mut config: CodexConfigPatch,
        target: CodexWslSync,
        stamp: Option<RouteAuth>,
    ) -> Result<Self, AppError> {
        target.validate()?;
        // A custom catalog stored on a Windows drive must remain reachable
        // from Linux, including distributions with a custom automount root.
        for (key, value) in &mut config.top {
            if key == MODEL_CATALOG_JSON {
                if let Some(path) = value
                    .as_str()
                    .filter(|path| path.contains('\\') || path.as_bytes().get(1) == Some(&b':'))
                {
                    *value = Value::from(translate_windows_path(&target.distribution, path)?);
                }
            }
        }
        Ok(Self {
            config,
            target,
            stamp,
        })
    }
}

fn translate_windows_path(distribution: &str, path: &str) -> Result<String, AppError> {
    #[cfg(windows)]
    {
        let bytes = wsl(&[
            "--distribution",
            distribution,
            "--exec",
            "wslpath",
            "-a",
            "-u",
            path,
        ])
        .map_err(AppError::Message)?;
        let path = String::from_utf8(bytes).map_err(|e| AppError::Message(e.to_string()))?;
        let path = path.trim_end_matches(['\r', '\n']);
        if !path.starts_with('/') {
            return Err(AppError::Message(
                "WSL could not translate the custom model catalog path".into(),
            ));
        }
        Ok(path.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (distribution, path);
        Err(AppError::Message(
            "Windows path translation requires WSL on Windows".into(),
        ))
    }
}

fn map_endpoint(value: &str, host: &str) -> String {
    if host.is_empty() {
        return value.to_string();
    }
    let Ok(mut url) = url::Url::parse(value) else {
        return value.to_string();
    };
    if matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    ) && url.set_host(Some(host)).is_ok()
    {
        return url.to_string();
    }
    value.to_string()
}
impl TomlDocPatch for WslConfigPatch {
    fn apply_to(&self, path: &Path, doc: &mut DocumentMut) -> Result<(), LiveWriteError> {
        let mut config = self.config.clone();
        let login = path
            .parent()
            .and_then(|dir| std::fs::read(dir.join("auth.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|auth| {
                crate::codex_config::codex_auth_has_credential_login_material(&auth)
            });
        match &mut config.route {
            RouteWrite::Custom(table) | RouteWrite::Own { table, .. } => {
                if matches!(self.stamp, Some(RouteAuth::Bearer | RouteAuth::EnvKey)) {
                    table.insert("requires_openai_auth", toml_edit::value(login));
                }
            }
            _ => {}
        }
        // Strict Codex reloads require an absolute Linux catalog path.
        if config.catalog && !config.top.iter().any(|(key, _)| key == MODEL_CATALOG_JSON) {
            config.top.push((
                MODEL_CATALOG_JSON.into(),
                Value::from(format!("{}/{}", self.target.config_dir, CATALOG_FILENAME)),
            ));
        }
        config.apply_to(path, doc)?;
        if let Some(item) = doc.get_mut("openai_base_url") {
            if let Some(url) = item.as_str() {
                *item = toml_edit::value(map_endpoint(url, &self.target.proxy_host));
            }
        }
        // Leave unrelated provider tables and MCP URLs untouched.
        let selector = doc
            .get("model_provider")
            .and_then(Item::as_str)
            .map(str::to_string);
        if let Some(table) = selector.and_then(|id| {
            doc.get_mut("model_providers")?
                .get_mut(&id)?
                .as_table_like_mut()
        }) {
            if let Some(item) = table.get_mut("base_url") {
                if let Some(url) = item.as_str() {
                    *item = toml_edit::value(map_endpoint(url, &self.target.proxy_host));
                }
            }
        }
        Ok(())
    }
}

#[cfg(any(windows, test))]
fn decode_distributions(bytes: &[u8]) -> Vec<String> {
    let text = if bytes.contains(&0) {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut names: Vec<String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(windows)]
fn wsl(args: &[&str]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new("wsl.exe")
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start WSL: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let read = |stream: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream
                .take(64 * 1024)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        })
    };
    let out = read(Box::new(stdout));
    let err = read(Box::new(stderr));
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(match result {
                    Err(e) => format!("Could not wait for WSL: {e}"),
                    _ => "WSL did not respond within 15 seconds".to_string(),
                });
            }
        }
    };
    let stdout = out
        .join()
        .map_err(|_| "WSL output reader failed")?
        .map_err(|e| e.to_string())?;
    let stderr = err
        .join()
        .map_err(|_| "WSL error reader failed")?
        .map_err(|e| e.to_string())?;
    if !status?.success() {
        return Err(format!(
            "WSL command failed: {}",
            String::from_utf8_lossy(&stderr).trim()
        ));
    }
    Ok(stdout)
}

pub fn distributions() -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        wsl(&["--list", "--quiet"]).map(|bytes| decode_distributions(&bytes))
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}
pub fn resolve_config_dir(distribution: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        if !distributions()?.iter().any(|name| name == distribution) {
            return Err("The selected WSL distribution is not installed".into());
        }
        let bytes = wsl(&["--distribution", distribution, "--exec", "sh", "-c", "if [ -n \"$CODEX_HOME\" ]; then printf '%s' \"$CODEX_HOME\"; else printf '%s/.codex' \"$HOME\"; fi"])?;
        let config_dir = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        let target = CodexWslSync {
            distribution: distribution.into(),
            config_dir,
            proxy_host: String::new(),
        };
        target.validate().map_err(|e| e.to_string())?;
        Ok(target.config_dir)
    }
    #[cfg(not(windows))]
    {
        let _ = distribution;
        Err("WSL sync is available on Windows only".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::patch::LivePatch;
    use crate::live::project::codex::proxy_route_table;

    fn target() -> CodexWslSync {
        CodexWslSync {
            distribution: "Ubuntu-24.04".into(),
            config_dir: "/home/test/.codex".into(),
            proxy_host: String::new(),
        }
    }
    fn patch() -> WslConfigPatch {
        WslConfigPatch {
            config: CodexConfigPatch {
                top: vec![("model".into(), Value::from("gpt-test"))],
                nested: vec![],
                exclusive: vec![],
                outgoing: vec![],
                retired: vec![],
                route: RouteWrite::Custom(proxy_route_table(
                    "test",
                    "http://127.0.0.1:15721/v1",
                    true,
                )),
                catalog: true,
            },
            target: target(),
            stamp: Some(RouteAuth::Bearer),
        }
    }
    fn apply(patch: &WslConfigPatch, path: &Path, text: &str) -> String {
        String::from_utf8(patch.apply(path, Some(text.as_bytes())).unwrap()).unwrap()
    }

    #[test]
    fn windows_directory_is_unc_and_keeps_spaces_and_unicode() {
        let mut target = target();
        target.config_dir = "/home/测试 user/.codex".into();
        assert_eq!(
            target.windows_dir().unwrap().to_string_lossy(),
            r"\\wsl.localhost\Ubuntu-24.04\home\测试 user\.codex"
        );
    }

    #[test]
    fn rejects_invalid_distribution_directory_and_host() {
        for distribution in ["", "--exec", "Ubuntu\\home", "Ubuntu/../x", "x\ny"] {
            assert!(
                CodexWslSync {
                    distribution: distribution.into(),
                    ..target()
                }
                .validate()
                .is_err(),
                "{distribution}"
            );
        }
        for config_dir in [
            "",
            "/",
            "~/.codex",
            "C:\\codex",
            "//home/x",
            "/home/../x",
            "/home/./x",
            "/home//x",
            "/home/x/",
            "/home/x\n",
        ] {
            assert!(
                CodexWslSync {
                    config_dir: config_dir.into(),
                    ..target()
                }
                .validate()
                .is_err(),
                "{config_dir}"
            );
        }
        for proxy_host in ["http://host", "host:1234", "host/path", "user@host", "x\ny"] {
            assert!(
                CodexWslSync {
                    proxy_host: proxy_host.into(),
                    ..target()
                }
                .validate()
                .is_err(),
                "{proxy_host}"
            );
        }
        for proxy_host in ["", "127.0.0.1", "172.30.16.1", "windows.local", "[::1]"] {
            assert!(
                CodexWslSync {
                    proxy_host: proxy_host.into(),
                    ..target()
                }
                .validate()
                .is_ok(),
                "{proxy_host}"
            );
        }
    }

    #[test]
    fn reads_utf16_and_utf8_wsl_lists() {
        let bytes: Vec<_> = "\u{feff}Ubuntu\r\nDebian\r\nUbuntu\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_distributions(&bytes), vec!["Debian", "Ubuntu"]);
        assert_eq!(
            decode_distributions(b"Ubuntu\nDebian\n"),
            vec!["Debian", "Ubuntu"]
        );
        assert!(decode_distributions(b"\r\n").is_empty());
    }

    #[test]
    fn preserves_linux_settings_and_uses_absolute_linux_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = "# Linux settings\ncli_auth_credentials_store = \"keyring\"\n[mcp_servers.local]\ncommand = \"/usr/bin/mcp\"\n[projects.\"/home/test/project\"]\ntrust_level = \"trusted\"\n";
        let text = apply(&patch(), &path, original);
        assert!(text.contains("# Linux settings"));
        assert!(text.contains("command = \"/usr/bin/mcp\""));
        assert!(text.contains("[projects.\"/home/test/project\"]"));
        let doc: toml::Value = text.parse().unwrap();
        assert_eq!(doc["model"].as_str(), Some("gpt-test"));
        assert_eq!(doc["cli_auth_credentials_store"].as_str(), Some("keyring"));
        assert_eq!(
            doc[MODEL_CATALOG_JSON].as_str(),
            Some("/home/test/.codex/cc-switch-model-catalog.json")
        );
        assert_eq!(
            doc["model_providers"]["custom"]["requires_openai_auth"].as_bool(),
            Some(false)
        );
    }

    #[test]
    fn wsl_login_decides_requires_auth_and_is_never_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let auth = br#"{"tokens":{"access_token":"linux-access","refresh_token":"linux-refresh","id_token":"linux-id","account_id":"linux"}}"#;
        std::fs::write(dir.path().join("auth.json"), auth).unwrap();
        let text = apply(&patch(), &dir.path().join("config.toml"), "");
        let doc: toml::Value = text.parse().unwrap();
        assert_eq!(
            doc["model_providers"]["custom"]["requires_openai_auth"].as_bool(),
            Some(true)
        );
        assert_eq!(std::fs::read(dir.path().join("auth.json")).unwrap(), auth);
    }

    #[test]
    fn nat_host_changes_only_the_published_loopback_endpoint() {
        let mut patch = patch();
        patch.target.proxy_host = "172.30.16.1".into();
        let text = apply(&patch, Path::new("/nonexistent/test/config.toml"), "[mcp_servers.local]\nurl = \"http://127.0.0.1:8000\"\n[model_providers.other]\nbase_url = \"http://localhost:9000/v1\"\n");
        let doc: toml::Value = text.parse().unwrap();
        assert_eq!(
            doc["model_providers"]["custom"]["base_url"].as_str(),
            Some("http://172.30.16.1:15721/v1")
        );
        assert_eq!(
            doc["model_providers"]["other"]["base_url"].as_str(),
            Some("http://localhost:9000/v1")
        );
        assert_eq!(
            doc["mcp_servers"]["local"]["url"].as_str(),
            Some("http://127.0.0.1:8000")
        );
        assert_eq!(
            map_endpoint("https://api.example/v1", "172.30.16.1"),
            "https://api.example/v1"
        );
        assert_eq!(
            map_endpoint("http://[::1]:15721/v1", "172.30.16.1"),
            "http://172.30.16.1:15721/v1"
        );
    }

    #[test]
    fn pause_official_login_keeps_requires_auth_disabled_in_wsl() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("auth.json"),
            br#"{"tokens":{"access_token":"linux","refresh_token":"linux","id_token":"linux"}}"#,
        )
        .unwrap();
        let mut patch = patch();
        patch.stamp = None;
        patch.config.route = RouteWrite::Custom(proxy_route_table(
            "test",
            "http://localhost:15721/v1",
            false,
        ));
        let text = apply(&patch, &dir.path().join("config.toml"), "");
        let doc: toml::Value = text.parse().unwrap();
        assert_ne!(
            doc["model_providers"]["custom"]
                .get("requires_openai_auth")
                .and_then(toml::Value::as_bool),
            Some(true)
        );
    }

    #[test]
    fn official_proxy_and_explicit_linux_catalog_are_preserved() {
        let mut patch = patch();
        patch.target.proxy_host = "172.30.16.1".into();
        patch.config.route = RouteWrite::OfficialProxy {
            base_url: "http://localhost:15721/v1".into(),
            unified: false,
        };
        patch.config.top.push((
            MODEL_CATALOG_JSON.into(),
            Value::from("/opt/models/catalog.json"),
        ));
        let text = apply(&patch, Path::new("/nonexistent/test/config.toml"), "");
        let doc: toml::Value = text.parse().unwrap();
        assert_eq!(
            doc["openai_base_url"].as_str(),
            Some("http://172.30.16.1:15721/v1")
        );
        assert_eq!(
            doc[MODEL_CATALOG_JSON].as_str(),
            Some("/opt/models/catalog.json")
        );
    }

    #[test]
    fn malformed_wsl_config_fails_before_any_file_is_staged() {
        use crate::live::engine::{plan, LiveFile};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "model = [\n").unwrap();
        assert!(plan(&LiveFile::private(&path), &patch()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "model = [\n");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn settings_round_trip_and_default_off() {
        let settings = crate::settings::AppSettings::default();
        assert!(settings.codex_wsl_sync.is_none());
        let settings = crate::settings::AppSettings {
            codex_wsl_sync: Some(target()),
            ..settings
        };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["codexWslSync"]["configDir"], "/home/test/.codex");
        let restored: crate::settings::AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(restored.codex_wsl_sync, settings.codex_wsl_sync);
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_does_not_discover_or_apply_wsl_targets() {
        assert!(configured().unwrap().is_none());
        assert!(distributions().unwrap().is_empty());
        assert!(resolve_config_dir("Ubuntu").is_err());
    }
}
