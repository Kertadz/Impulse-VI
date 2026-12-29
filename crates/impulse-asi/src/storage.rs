//! All runtime file access is scoped to the host's existing mods directory.
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;

fn module_path(module: Option<HMODULE>) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(&buf[..len]));
    path.is_absolute().then_some(path)
}

pub struct ModsDir {
    path: PathBuf,
    pub host: PathBuf,
    // Keep the directory from being renamed or replaced while the worker uses it.
    _directory: File,
}

impl ModsDir {
    pub fn locate(module_id: usize) -> Option<Self> {
        let host = module_path(None)?;
        let plugin = module_path(Some(HMODULE(module_id as *mut _)))?;
        Self::open(&host, &plugin).ok()
    }

    pub fn host_sdl(&self) -> PathBuf {
        self.host.with_file_name("SDL3.dll")
    }

    fn open(host: &Path, plugin: &Path) -> io::Result<Self> {
        let default = crate::port::game_root(host)
            .filter(|p| p.is_absolute())
            .ok_or(io::ErrorKind::InvalidInput)?;
        let parent = plugin.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let local = host.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let bin = local
            .file_name()
            .is_some_and(|d| d.eq_ignore_ascii_case("bin") || d.eq_ignore_ascii_case("UltraCore"));
        let root = [
            Some(default),
            Some(local),
            if bin { local.parent() } else { None },
        ]
        .into_iter()
        .flatten()
        .find(|root| {
            parent
                .parent()
                .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
        })
        .ok_or(io::ErrorKind::InvalidInput)?;
        let path = root.join("mods");
        let valid = [path.as_path(), &root.join("plugins")]
            .iter()
            .any(|dir| parent.as_os_str().eq_ignore_ascii_case(dir.as_os_str()));
        if !valid {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let directory = OpenOptions::new()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(&path)?;
        let meta = directory.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            path,
            host: host.to_owned(),
            _directory: directory,
        })
    }

    pub fn read_ini(&self, defaults: &str) -> io::Result<String> {
        let path = self.path.join("impulse_vi.ini");
        let mut file = match OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&path)
        {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                File::create_new(path)?.write_all(defaults.as_bytes())?;
                return Ok(defaults.to_owned());
            }
            Err(err) => return Err(err),
        };
        check_file(&file)?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(text)
    }

    pub fn open_log(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(self.path.join("impulse_vi.log"))?;
        // Validate the open handle before truncating an existing log.
        check_file(&file)?;
        file.set_len(0)?;
        Ok(file)
    }
}

fn check_file(file: &File) -> io::Result<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)?;
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 || info.nNumberOfLinks != 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_existing_host_mods_can_receive_files() {
        let root = std::env::temp_dir().join(format!(
            "impulse-mods-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let host = root.join("vodka.exe");
        let mods = root.join("mods");
        let plugin = mods.join("impulse_vi.asi");
        fs::create_dir(&root).unwrap();
        assert!(ModsDir::open(&host, &plugin).is_err());
        assert!(!mods.exists());
        fs::create_dir(&mods).unwrap();
        let suspect = root.join("versions/v3.1.0/suspect-classic.exe");
        assert_eq!(
            ModsDir::open(&suspect, &plugin).unwrap().host_sdl(),
            suspect.with_file_name("SDL3.dll")
        );
        assert!(ModsDir::open(&root.join("bin/larp.exe"), &plugin).is_ok());
        assert!(ModsDir::open(&root.join("random/game.exe"), &plugin).is_err());
        assert!(ModsDir::open(&host, &root.join("impulse_vi.asi")).is_err());
        assert!(ModsDir::open(&host, Path::new("mods/impulse_vi.asi")).is_err());
        let dir = ModsDir::open(&host, &plugin).unwrap();
        assert_eq!(dir.read_ini("enabled = true").unwrap(), "enabled = true");
        assert_eq!(dir.read_ini("other").unwrap(), "enabled = true");
        crate::logger::configure(Some(&dir), false);
        crate::logger::always("disabled");
        assert!(!mods.join("impulse_vi.log").exists());
        let original = root.join("other.txt");
        fs::write(&original, "untouched").unwrap();
        let log = mods.join("impulse_vi.log");
        fs::hard_link(&original, &log).unwrap();
        assert!(dir.open_log().is_err());
        assert_eq!(fs::read_to_string(&original).unwrap(), "untouched");
        fs::remove_file(&log).unwrap();
        crate::logger::configure(Some(&dir), true);
        crate::logger::info("enabled");
        crate::logger::configure(Some(&dir), false);
        crate::logger::warn("disabled");
        assert_eq!(fs::read_to_string(&log).unwrap().trim(), "[INFO] enabled");
        drop(dir);
        fs::remove_dir_all(root).unwrap();
    }
}
