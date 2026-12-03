use crate::config::{default_game_root, home_dir, MemorySettings};
use crate::error::{LauncherError, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Eine erkannte Java-Installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntime {
    pub path: PathBuf,
    pub major: u32,
    pub version: String,
    pub vendor: Option<String>,
    pub arch: String,
}

impl JavaRuntime {
    pub fn label(&self) -> String {
        match &self.vendor {
            Some(vendor) => format!("Java {} ({vendor}, {})", self.major, self.arch),
            None => format!("Java {} ({})", self.major, self.arch),
        }
    }
}

/// Ergebnis von `java -XshowSettings:properties -version`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JavaProbe {
    pub version: Option<String>,
    pub major: Option<u32>,
    pub arch: Option<String>,
    pub vendor: Option<String>,
}

/// Baut die RAM-Argumente für den Spielprozess.
pub fn memory_args(memory: &MemorySettings) -> Result<Vec<String>> {
    memory.validate()?;
    Ok(vec![
        format!("-Xms{}M", memory.min_mb),
        format!("-Xmx{}M", memory.max_mb),
    ])
}

/// Akzeptiert sowohl `1.8.0_402` als auch moderne Schemata wie `17.0.10` oder `21`.
pub fn parse_java_major(value: &str) -> Option<u32> {
    let clean = value.trim().trim_matches('"');
    if clean.is_empty() {
        return None;
    }
    // `1.8.0_402` and Mojang's `8u74-cacert…` both mean 8. Splitting on `.`,
    // `_`, `-` and `+` missed the `u` form and made every Java 8 runtime look
    // unreadable, so the leading digits decide.
    let rest = clean.strip_prefix("1.").unwrap_or(clean);
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Liest die Properties-Zeilen von `-XshowSettings:properties`.
pub fn parse_java_properties(output: &str) -> JavaProbe {
    let mut properties = std::collections::HashMap::new();
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.starts_with("java.") || key.starts_with("os.") {
            properties.insert(key.to_string(), value.trim().to_string());
        }
    }

    let version = properties
        .get("java.version")
        .or_else(|| properties.get("java.runtime.version"))
        .cloned()
        .or_else(|| {
            // Fallback auf die Banner-Zeile: openjdk version "17.0.10" 2024-01-16
            let banner = output
                .lines()
                .find(|line| line.contains(" version \""))
                .and_then(|line| line.split('"').nth(1));
            banner.map(str::to_string)
        });

    JavaProbe {
        major: version.as_deref().and_then(parse_java_major),
        version,
        arch: properties.get("os.arch").cloned(),
        vendor: properties
            .get("java.vendor")
            .or_else(|| properties.get("java.vm.vendor"))
            .cloned(),
    }
}

/// Startet `java -XshowSettings:properties -version` und liest die Ausgabe.
pub async fn probe_java(path: &Path) -> Result<JavaRuntime> {
    let mut command = tokio::process::Command::new(path);
    command.arg("-XshowSettings:properties").arg("-version");
    // Sonst blitzt bei jeder Java-Erkennung ein Konsolenfenster auf.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = command
        .output()
        .await
        .map_err(|error| LauncherError::Spawn(format!("{}: {error}", path.display())))?;

    // Die Properties landen bei Java auf stderr, das Banner teilweise auf stdout.
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));

    let probe = parse_java_properties(&text);
    let Some(major) = probe.major else {
        return Err(LauncherError::ProcessFailed(format!(
            "{} liefert keine erkennbare Java-Version",
            path.display()
        )));
    };

    Ok(JavaRuntime {
        path: path.to_path_buf(),
        major,
        version: probe.version.unwrap_or_else(|| format!("{major}")),
        vendor: probe.vendor,
        arch: probe
            .arch
            .unwrap_or_else(|| std::env::consts::ARCH.to_string()),
    })
}

/// Löst einen Nutzerpfad auf: Datei, Installationsverzeichnis oder `bin/java`.
pub fn resolve_java_executable(path: &Path) -> PathBuf {
    if path.is_dir() {
        if let Some(candidate) = java_candidates(path)
            .into_iter()
            .find(|candidate| candidate.is_file())
        {
            return candidate;
        }
    }
    path.to_path_buf()
}

/// Every layout a JDK home comes in: plain `bin/java`, a macOS `.jdk` bundle
/// (`Contents/Home`) and Mojang's runtime (`jre.bundle/Contents/Home`).
fn java_candidates(home: &Path) -> Vec<PathBuf> {
    vec![
        java_binary(home),
        home.join("Contents")
            .join("Home")
            .join("bin")
            .join(java_name()),
        home.join("jre.bundle")
            .join("Contents")
            .join("Home")
            .join("bin")
            .join(java_name()),
        home.join("jre").join("bin").join(java_name()),
    ]
}

fn java_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

fn java_binary(home: &Path) -> PathBuf {
    home.join("bin").join(java_name())
}

/// Sammelt alle plausiblen Java-Executables auf diesem System.
pub fn candidate_paths() -> Vec<PathBuf> {
    candidate_paths_in(&default_game_root())
}

/// Kandidaten inklusive der vom Launcher selbst installierten Runtimes unter
/// `<game_root>/java/<komponente>` (macOS: `jre.bundle/Contents/Home/bin/java`).
pub fn candidate_paths_in(game_root: &Path) -> Vec<PathBuf> {
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();

    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        let home = PathBuf::from(java_home);
        let binary = resolve_java_executable(&home);
        if binary.is_file() {
            found.insert(binary);
        }
    }

    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let binary = dir.join(java_name());
            if binary.is_file() {
                found.insert(binary);
            }
        }
    }

    // Mojang's own launcher nests its runtime under
    // `runtime/<component>/<platform>/<component>/bin/java` on Windows and
    // `.../jre.bundle/Contents/Home/bin/java` on macOS, so this one root needs
    // a deeper walk. The other roots keep the cheap depth.
    collect_java_from(&game_root.join("runtime"), 7, &mut found);
    for (root, depth) in scan_roots(game_root) {
        collect_java_from(&root, depth, &mut found);
    }
    #[cfg(target_os = "macos")]
    for base in ["/opt/homebrew/opt", "/usr/local/opt"] {
        collect_homebrew_java(Path::new(base), &mut found);
    }

    found.into_iter().collect()
}

/// Search roots plus the depth each one needs. Homebrew is handled separately
/// by [`collect_homebrew_java`], so its `opt` folder is not walked wholesale.
fn scan_roots(game_root: &Path) -> Vec<(PathBuf, usize)> {
    let mut roots: Vec<(PathBuf, usize)> = Vec::new();

    // Vom Installer geladene Runtimes: java/<komponente> (macOS im jre.bundle).
    roots.push((game_root.join("java"), 3));

    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(key) {
                let base = PathBuf::from(base);
                roots.push((base.join("Java"), 3));
                roots.push((base.join("Eclipse Adoptium"), 3));
                roots.push((base.join("Microsoft"), 3));
                roots.push((base.join("Zulu"), 3));
                roots.push((base.join("BellSoft"), 3));
                roots.push((base.join("Programs").join("Eclipse Adoptium"), 3));
            }
        }
    } else {
        roots.push((PathBuf::from("/usr/lib/jvm"), 3));
        roots.push((PathBuf::from("/usr/java"), 3));
        roots.push((PathBuf::from("/opt/java"), 3));
        roots.push((PathBuf::from("/Library/Java/JavaVirtualMachines"), 3));
        roots.push((
            home_dir().join(".sdkman").join("candidates").join("java"),
            3,
        ));
        if cfg!(target_os = "macos") {
            // A GUI app started from Finder does not inherit the shell PATH,
            // so Homebrew's `java` symlink is usually invisible. The JDK
            // bundles themselves are not.
            roots.push((
                home_dir()
                    .join("Library")
                    .join("Java")
                    .join("JavaVirtualMachines"),
                3,
            ));
        }
    }

    roots
}

/// Homebrew keeps JDKs in `opt/openjdk*`; only those entries are checked, so
/// the scan does not walk every installed formula.
#[cfg(target_os = "macos")]
fn collect_homebrew_java(base: &Path, out: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("openjdk") {
            continue;
        }
        collect_java_from(&entry.path().join("libexec"), 2, out);
    }
}

fn collect_java_from(root: &Path, depth: usize, out: &mut BTreeSet<PathBuf>) {
    if depth == 0 || !root.exists() {
        return;
    }
    if root.is_file() {
        if root.file_name().and_then(|name| name.to_str()) == Some(java_name()) {
            out.insert(root.to_path_buf());
        }
        return;
    }

    if let Some(binary) = java_candidates(root)
        .into_iter()
        .find(|candidate| candidate.is_file())
    {
        out.insert(binary);
        return;
    }

    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_java_from(&path, depth - 1, out);
        }
    }
}

/// Probt alle Kandidaten und liefert die tatsächlich startbaren Runtimes.
pub async fn detect_all() -> Vec<JavaRuntime> {
    detect_all_in(&default_game_root()).await
}

pub async fn detect_all_in(game_root: &Path) -> Vec<JavaRuntime> {
    let mut runtimes = Vec::new();
    for candidate in candidate_paths_in(game_root) {
        if let Ok(runtime) = probe_java(&candidate).await {
            runtimes.push(runtime);
        }
    }
    runtimes
}

/// Wählt die passende Java-Version: exakter Treffer zuerst, sonst die kleinste
/// Version, die die Anforderung noch erfüllt.
pub fn pick_runtime(mut runtimes: Vec<JavaRuntime>, required: u32) -> Option<JavaRuntime> {
    runtimes.retain(|runtime| runtime.major >= required);
    runtimes.sort_by_key(|runtime| runtime.major);
    runtimes.into_iter().next()
}

/// Findet Java für einen Start. Ein expliziter Pfad gewinnt immer.
pub async fn find_java(explicit: Option<&Path>, required: u32) -> Result<JavaRuntime> {
    find_java_in(&default_game_root(), explicit, required).await
}

/// Wie [`find_java`], durchsucht aber auch die Runtimes dieser Installation.
pub async fn find_java_in(
    game_root: &Path,
    explicit: Option<&Path>,
    required: u32,
) -> Result<JavaRuntime> {
    if let Some(path) = explicit {
        let executable = resolve_java_executable(path);
        if !executable.is_file() {
            return Err(LauncherError::JavaNotFound);
        }
        let runtime = probe_java(&executable).await?;
        if runtime.major < required {
            return Err(LauncherError::JavaVersionMismatch {
                required,
                found: format!("Java {}", runtime.major),
            });
        }
        return Ok(runtime);
    }

    let runtimes = detect_all_in(game_root).await;
    let found = if runtimes.is_empty() {
        "keine Installation".to_string()
    } else {
        runtimes
            .iter()
            .map(|runtime| runtime.major.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };

    pick_runtime(runtimes, required).ok_or(LauncherError::JavaVersionMismatch { required, found })
}

/// Betriebssystem-Version im Format, das Minecraft-Regeln erwarten (`10.0.19045`).
pub fn os_version() -> String {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            if cfg!(windows) {
                let major = registry_value(
                    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                    "CurrentMajorVersionNumber",
                );
                let build = registry_value(
                    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                    "CurrentBuildNumber",
                );
                match (major, build) {
                    (Some(major), Some(build)) => format!("{major}.0.{build}"),
                    _ => "10.0".to_string(),
                }
            } else {
                String::new()
            }
        })
        .clone()
}

#[cfg(windows)]
fn registry_value(key: &str, value: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("reg")
        .args(["query", key, "/v", value])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find(|line| line.contains(value))
        .and_then(|line| line.split_whitespace().last())
        .map(str::to_string)
}

#[cfg(not(windows))]
fn registry_value(_key: &str, _value: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_modern_majors() {
        assert_eq!(parse_java_major("1.8.0_402"), Some(8));
        assert_eq!(parse_java_major("17.0.10"), Some(17));
        assert_eq!(parse_java_major("21"), Some(21));
        assert_eq!(parse_java_major("\"21.0.1\""), Some(21));
        assert_eq!(parse_java_major("8u74-cacert462b08"), Some(8));
        assert_eq!(parse_java_major("8u51"), Some(8));
        assert_eq!(parse_java_major(""), None);
        assert_eq!(parse_java_major("openjdk"), None);
    }

    #[test]
    fn finds_java_inside_a_macos_jdk_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("temurin-17.jdk");
        let home = bundle.join("Contents").join("Home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let binary = home.join("bin").join(java_name());
        std::fs::write(&binary, b"java").unwrap();

        assert_eq!(resolve_java_executable(&bundle), binary);

        let mut found = BTreeSet::new();
        collect_java_from(dir.path(), 3, &mut found);
        assert!(found.contains(&binary), "JDK-Bundle muss gefunden werden");
    }

    #[test]
    fn finds_java_inside_mojangs_runtime_layout() {
        let dir = tempfile::tempdir().unwrap();
        let component = dir.path().join("java-runtime-gamma");
        let home = component.join("jre.bundle").join("Contents").join("Home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let binary = home.join("bin").join(java_name());
        std::fs::write(&binary, b"java").unwrap();

        assert_eq!(resolve_java_executable(&component), binary);

        let mut found = BTreeSet::new();
        collect_java_from(dir.path(), 3, &mut found);
        assert!(
            found.contains(&binary),
            "Mojang-Runtime muss gefunden werden"
        );
    }

    #[test]
    fn reads_properties_and_banner() {
        let output = "\
Property settings:
    java.version = 17.0.10
    java.vendor = Eclipse Adoptium
    os.arch = amd64
    user.dir = C:\\spiel
";
        let probe = parse_java_properties(output);
        assert_eq!(probe.major, Some(17));
        assert_eq!(probe.version.as_deref(), Some("17.0.10"));
        assert_eq!(probe.vendor.as_deref(), Some("Eclipse Adoptium"));
        assert_eq!(probe.arch.as_deref(), Some("amd64"));
    }

    #[test]
    fn falls_back_to_version_banner() {
        let probe = parse_java_properties("openjdk version \"1.8.0_402\" 2024-01-16\n");
        assert_eq!(probe.major, Some(8));
    }

    #[test]
    fn memory_args_follow_settings() {
        let args = memory_args(&MemorySettings::new(2048, 8192)).unwrap();
        assert_eq!(args, vec!["-Xms2048M", "-Xmx8192M"]);
    }

    #[test]
    fn invalid_memory_never_produces_args() {
        assert!(memory_args(&MemorySettings::new(8192, 2048)).is_err());
    }

    #[test]
    fn picks_smallest_sufficient_major() {
        let runtime = |major| JavaRuntime {
            path: PathBuf::from(format!("C:/jdk{major}/bin/java.exe")),
            major,
            version: major.to_string(),
            vendor: None,
            arch: "x64".to_string(),
        };
        let picked = pick_runtime(vec![runtime(21), runtime(17), runtime(8)], 17).unwrap();
        assert_eq!(picked.major, 17);
        assert!(pick_runtime(vec![runtime(8)], 17).is_none());
    }

    #[test]
    fn resolves_install_directory_to_binary() {
        let resolved = resolve_java_executable(Path::new("C:/definitiv/nicht/vorhanden"));
        assert_eq!(resolved, PathBuf::from("C:/definitiv/nicht/vorhanden"));
    }
}
