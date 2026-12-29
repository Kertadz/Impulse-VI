//! Port selection shared by the ASI and the offline configurator.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Port {
    Vodka,
    Continued,
    Tequila,
    Suspect,
    Larp,
    Ultra,
    Native,
    Generic,
}

impl Port {
    pub fn detect(host: &Path) -> Self {
        let name = host
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        match name.as_str() {
            "vodka.exe" => Self::Vodka,
            "vodka-continued.exe" => Self::Continued,
            "tequila.exe" => Self::Tequila,
            "larp.exe" | "larp-znver5.exe" => Self::Larp,
            "ultracore.exe" => Self::Ultra,
            "suspect.exe" | "suspect-classic.exe" => Self::Suspect,
            "suspect-native.exe" | "tequila-native.exe" => Self::Native,
            _ => Self::Generic,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Vodka => "VODKA",
            Self::Continued => "Continued",
            Self::Tequila => "Tequila",
            Self::Suspect => "Suspect Classic",
            Self::Larp => "Larp More Better",
            Self::Ultra => "UltraCore",
            Self::Native => "Native",
            Self::Generic => "SDL3",
        }
    }
}

pub fn game_root(host: &Path) -> Option<&Path> {
    let dir = host.parent()?;
    if matches!(Port::detect(host), Port::Suspect | Port::Generic) {
        if let Some(versions) = dir.parent() {
            if versions
                .file_name()
                .is_some_and(|f| f.eq_ignore_ascii_case("versions"))
            {
                return versions.parent();
            }
        }
    }
    Some(dir)
}

fn version(path: &Path) -> Option<Vec<u32>> {
    path.file_name()?
        .to_str()?
        .strip_prefix('v')?
        .split('.')
        .map(|n| n.parse().ok())
        .collect()
}

// Standalone diagnostics use the newest installed Classic SDL, never a DLL
// found on PATH. The plugin always uses the running build's own directory.
#[allow(dead_code)]
pub fn installed(root: &Path) -> (Port, PathBuf) {
    for file in [
        "vodka-continued.exe",
        "vodka.exe",
        "tequila.exe",
        "suspect-classic.exe",
        "suspect.exe",
        "larp.exe",
        "larp-znver5.exe",
        "UltraCore.exe",
        "bin/larp.exe",
        "bin/larp-znver5.exe",
        "UltraCore/UltraCore.exe",
    ] {
        if root.join(file).is_file() {
            return (
                Port::detect(Path::new(file)),
                root.join(file).with_file_name("SDL3.dll"),
            );
        }
    }
    if let Ok(dirs) = root.join("versions").read_dir() {
        if let Some((_, dll)) = dirs
            .flatten()
            .filter_map(|e| {
                let dir = e.path();
                let v = version(&dir)?;
                let dll = dir.join("SDL3.dll");
                (dir.join("suspect-classic.exe").is_file() && dll.is_file()).then_some((v, dll))
            })
            .max_by_key(|(n, _)| n.clone())
        {
            return (Port::Suspect, dll);
        }
    }
    (Port::Generic, root.join("SDL3.dll"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detect_shared_and_local_mods() {
        let p = Path::new("C:/Suspect/versions/v3.1.0/suspect-classic.exe");
        assert_eq!(game_root(p), Some(Path::new("C:/Suspect")));
        assert_eq!(Port::detect(Path::new("SUSPECT-NATIVE.exe")), Port::Native);
        assert_eq!(
            Port::detect(Path::new("vodka-continued.exe")),
            Port::Continued
        );
        assert_eq!(Port::detect(Path::new("tequila.exe")), Port::Tequila);
        assert_eq!(Port::detect(Path::new("fork.exe")), Port::Generic);
        assert_eq!(Port::detect(Path::new("larp-znver5.exe")), Port::Larp);
        assert_eq!(Port::detect(Path::new("UltraCore.exe")), Port::Ultra);
        assert!(version(Path::new("v3.10.0")) > version(Path::new("v3.9.1")));
    }
}
