//! Save only the INI beside the configurator. The webview supplies no path.
use std::{
    fs,
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
const MAX: usize = 65536;

pub struct Profile {
    dir: PathBuf,
    last: String,
}
impl Profile {
    pub fn open(dir: &Path) -> Option<Self> {
        if !dir.file_name()?.eq_ignore_ascii_case("mods") {
            return None;
        }
        let meta = fs::symlink_metadata(dir).ok()?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
            return None;
        }
        let target = dir.join("impulse_vi.ini");
        let meta = fs::symlink_metadata(&target).ok()?;
        if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > MAX as u64 {
            return None;
        }
        let last = fs::read_to_string(target).ok()?;
        Some(Self {
            dir: dir.to_owned(),
            last,
        })
    }
    pub fn raw(&self) -> &str {
        &self.last
    }
    pub fn save(&mut self, text: &str) -> io::Result<()> {
        if text.len() > MAX || text.contains('\0') || !text.to_ascii_lowercase().contains("enabled")
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if Self::open(&self.dir).is_none_or(|p| p.last != self.last) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let temp = self
            .dir
            .join(format!("impulse_vi.{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if Self::open(&self.dir).is_none_or(|p| p.last != self.last) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(&temp, self.dir.join("impulse_vi.ini"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        } else {
            self.last = text.to_owned();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_external_change_and_stays_local() {
        let root = std::env::temp_dir().join(format!("profile130-{}", std::process::id()));
        let dir = root.join("mods");
        fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("impulse_vi.ini");
        fs::write(&ini, "enabled=true").unwrap();
        assert!(Profile::open(&root).is_none());
        let mut p = Profile::open(&dir).unwrap();
        p.save("enabled=false").unwrap();
        assert_eq!(fs::read_to_string(&ini).unwrap(), "enabled=false");
        fs::write(&ini, "enabled=1").unwrap();
        assert!(p.save("enabled=false").is_err());
        assert_eq!(fs::read_to_string(&ini).unwrap(), "enabled=1");
        fs::remove_file(ini).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
