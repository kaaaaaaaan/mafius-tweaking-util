use crate::types::{RegHive, RegValue};
use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub enum StoreError {
    Io(String),
    Unsupported(String),
    AccessDenied(String),
    InvalidValue(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io(m) => write!(f, "Registry I/O error: {m}"),
            StoreError::Unsupported(m) => write!(f, "Unsupported operation: {m}"),
            StoreError::AccessDenied(m) => write!(f, "Access denied: {m}"),
            StoreError::InvalidValue(m) => write!(f, "Invalid registry value: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Abstraction over OS registry operations so snapshot/rollback and tweak logic
/// is 100% unit-testable without touching the live Windows registry.
pub trait SystemStore: Send + Sync {
    fn read_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<RegValue, StoreError>;
    fn write_reg(
        &self,
        hive: RegHive,
        path: &str,
        name: &str,
        value: &RegValue,
    ) -> Result<(), StoreError>;
    fn delete_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<(), StoreError>;
    fn list_subkeys(&self, hive: RegHive, path: &str) -> Result<Vec<String>, StoreError>;
    fn list_values(&self, hive: RegHive, path: &str) -> Result<Vec<(String, RegValue)>, StoreError>;
    fn key_exists(&self, hive: RegHive, path: &str) -> Result<bool, StoreError>;
    /// Deletes a registry subkey ONLY if it exists and has zero values and zero subkeys.
    /// Returns `Ok(true)` if the key was deleted, `Ok(false)` if absent or non-empty.
    fn delete_empty_key(&self, hive: RegHive, path: &str) -> Result<bool, StoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RegAddress {
    hive: RegHive,
    path: String,
    name: String,
}

impl RegAddress {
    fn new(hive: RegHive, path: &str, name: &str) -> Self {
        Self {
            hive,
            path: path.trim_matches('\\').to_ascii_lowercase(),
            name: name.to_ascii_lowercase(),
        }
    }
}

/// Deterministic in-memory store used exclusively in unit tests.
#[derive(Default)]
pub struct MockSystemStore {
    entries: Mutex<HashMap<RegAddress, (String, String, RegValue)>>,
    /// Tracks explicitly created/existing registry key paths `(hive, normalized_lowercase_path)`.
    keys: Mutex<std::collections::HashSet<(RegHive, String)>>,
}

impl MockSystemStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn record_key_chain(&self, hive: RegHive, path: &str) {
        let norm = path.trim_matches('\\').to_ascii_lowercase();
        if norm.is_empty() {
            return;
        }
        let mut keys = self.keys.lock().expect("mock store keys mutex poisoned");
        let mut cur = String::new();
        for seg in norm.split('\\') {
            if seg.is_empty() {
                continue;
            }
            if !cur.is_empty() {
                cur.push('\\');
            }
            cur.push_str(seg);
            keys.insert((hive, cur.clone()));
        }
    }

    /// Explicitly seeds an empty registry key (and its ancestor chain) without values.
    pub fn seed_key(&self, hive: RegHive, path: &str) {
        self.record_key_chain(hive, path);
    }

    pub fn seed(&self, hive: RegHive, path: &str, name: &str, value: RegValue) {
        let mut map = self.entries.lock().expect("mock store mutex poisoned");
        if value == RegValue::NotPresent {
            map.remove(&RegAddress::new(hive, path, name));
        } else {
            map.insert(
                RegAddress::new(hive, path, name),
                (path.trim_matches('\\').to_string(), name.to_string(), value),
            );
            drop(map);
            self.record_key_chain(hive, path);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.lock().expect("mock store mutex poisoned").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SystemStore for MockSystemStore {
    fn read_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<RegValue, StoreError> {
        let map = self.entries.lock().expect("mock store mutex poisoned");
        Ok(map
            .get(&RegAddress::new(hive, path, name))
            .map(|(_, _, v)| v.clone())
            .unwrap_or(RegValue::NotPresent))
    }

    fn write_reg(
        &self,
        hive: RegHive,
        path: &str,
        name: &str,
        value: &RegValue,
    ) -> Result<(), StoreError> {
        if *value == RegValue::NotPresent {
            return self.delete_reg(hive, path, name);
        }
        let mut map = self.entries.lock().expect("mock store mutex poisoned");
        map.insert(
            RegAddress::new(hive, path, name),
            (
                path.trim_matches('\\').to_string(),
                name.to_string(),
                value.clone(),
            ),
        );
        drop(map);
        self.record_key_chain(hive, path);
        Ok(())
    }

    fn delete_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<(), StoreError> {
        let mut map = self.entries.lock().expect("mock store mutex poisoned");
        map.remove(&RegAddress::new(hive, path, name));
        Ok(())
    }

    fn list_subkeys(&self, hive: RegHive, path: &str) -> Result<Vec<String>, StoreError> {
        let map = self.entries.lock().expect("mock store mutex poisoned");
        let prefix = path.trim_matches('\\').to_ascii_lowercase();
        let prefix_slash = if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix}\\")
        };
        let mut subs = std::collections::BTreeMap::new();
        for (addr, (orig_path, _, _)) in map.iter() {
            if addr.hive != hive {
                continue;
            }
            if prefix_slash.is_empty() {
                if let Some(first) = orig_path.split('\\').next() {
                    if !first.is_empty() {
                        subs.entry(first.to_ascii_lowercase())
                            .or_insert_with(|| first.to_string());
                    }
                }
            } else if addr.path.starts_with(&prefix_slash) {
                let rest = &orig_path[prefix_slash.len()..];
                if let Some(first) = rest.split('\\').next() {
                    if !first.is_empty() {
                        subs.entry(first.to_ascii_lowercase())
                            .or_insert_with(|| first.to_string());
                    }
                }
            }
        }
        Ok(subs.into_values().collect())
    }

    fn list_values(&self, hive: RegHive, path: &str) -> Result<Vec<(String, RegValue)>, StoreError> {
        let map = self.entries.lock().expect("mock store mutex poisoned");
        let target_path = path.trim_matches('\\').to_ascii_lowercase();
        let mut out: Vec<(String, RegValue)> = map
            .iter()
            .filter(|(addr, _)| addr.hive == hive && addr.path == target_path)
            .map(|(_, (_, orig_name, val))| (orig_name.clone(), val.clone()))
            .collect();
        out.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
        Ok(out)
    }

    fn key_exists(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
        let norm = path.trim_matches('\\').to_ascii_lowercase();
        let keys = self.keys.lock().expect("mock store keys mutex poisoned");
        Ok(keys.contains(&(hive, norm)))
    }

    fn delete_empty_key(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
        let norm = path.trim_matches('\\').to_ascii_lowercase();
        if norm.is_empty() {
            return Ok(false);
        }
        let map = self.entries.lock().expect("mock store mutex poisoned");
        let has_values = map
            .keys()
            .any(|addr| addr.hive == hive && addr.path == norm);
        if has_values {
            return Ok(false);
        }
        let mut keys = self.keys.lock().expect("mock store keys mutex poisoned");
        if !keys.contains(&(hive, norm.clone())) {
            return Ok(false);
        }
        let prefix = format!("{norm}\\");
        let has_subkeys = keys
            .iter()
            .any(|(h, k)| *h == hive && k.starts_with(&prefix));
        if has_subkeys {
            return Ok(false);
        }
        keys.remove(&(hive, norm));
        Ok(true)
    }
}

/// Live Windows registry store backed by `winreg`.
#[derive(Default)]
pub struct WindowsSystemStore;

impl WindowsSystemStore {
    pub fn new() -> Self {
        Self
    }

    #[cfg(windows)]
    fn open_root(hive: RegHive) -> winreg::RegKey {
        use winreg::enums::*;
        use winreg::RegKey;
        match hive {
            RegHive::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
            RegHive::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            RegHive::Hkcr => RegKey::predef(HKEY_CLASSES_ROOT),
            RegHive::Hku => RegKey::predef(HKEY_USERS),
        }
    }

    #[cfg(windows)]
    pub fn key_exists(&self, hive: RegHive, path: &str) -> bool {
        use winreg::enums::KEY_READ;
        Self::open_root(hive)
            .open_subkey_with_flags(path, KEY_READ)
            .is_ok()
    }

    #[cfg(windows)]
    fn map_io_err(err: std::io::Error) -> StoreError {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            StoreError::AccessDenied(err.to_string())
        } else {
            StoreError::Io(err.to_string())
        }
    }
}

impl SystemStore for WindowsSystemStore {
    #[cfg(windows)]
    fn read_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<RegValue, StoreError> {
        use winreg::enums::{KEY_READ, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ};
        let root = Self::open_root(hive);
        let key = match root.open_subkey_with_flags(path, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RegValue::NotPresent),
            Err(e) => return Err(Self::map_io_err(e)),
        };

        let raw = match key.get_raw_value(name) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RegValue::NotPresent),
            Err(e) => return Err(Self::map_io_err(e)),
        };

        match raw.vtype {
            REG_DWORD => {
                if raw.bytes.len() == 4 {
                    let v = u32::from_le_bytes([raw.bytes[0], raw.bytes[1], raw.bytes[2], raw.bytes[3]]);
                    Ok(RegValue::Dword(v))
                } else {
                    Err(StoreError::InvalidValue(format!(
                        "Unexpected DWORD byte length: {}",
                        raw.bytes.len()
                    )))
                }
            }
            REG_QWORD => {
                if raw.bytes.len() == 8 {
                    let mut buf = [0u8; 8];
                    buf.copy_from_slice(&raw.bytes);
                    Ok(RegValue::Qword(u64::from_le_bytes(buf)))
                } else {
                    Err(StoreError::InvalidValue(format!(
                        "Unexpected QWORD byte length: {}",
                        raw.bytes.len()
                    )))
                }
            }
            REG_SZ | REG_EXPAND_SZ => {
                let s: String = key.get_value(name).map_err(Self::map_io_err)?;
                Ok(RegValue::String(s))
            }
            REG_BINARY => Ok(RegValue::Binary(raw.bytes)),
            _other => Ok(RegValue::Binary(raw.bytes)),
        }
    }

    #[cfg(not(windows))]
    fn read_reg(&self, _hive: RegHive, _path: &str, _name: &str) -> Result<RegValue, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn write_reg(
        &self,
        hive: RegHive,
        path: &str,
        name: &str,
        value: &RegValue,
    ) -> Result<(), StoreError> {
        use winreg::enums::REG_BINARY;
        use winreg::RegValue as WinRegValue;

        if *value == RegValue::NotPresent {
            return self.delete_reg(hive, path, name);
        }

        let root = Self::open_root(hive);
        let (key, _disp) = root.create_subkey(path).map_err(Self::map_io_err)?;
        match value {
            RegValue::Dword(v) => key.set_value(name, v).map_err(Self::map_io_err)?,
            RegValue::Qword(v) => key.set_value(name, v).map_err(Self::map_io_err)?,
            RegValue::String(s) => key.set_value(name, s).map_err(Self::map_io_err)?,
            RegValue::Binary(bytes) => {
                let raw = WinRegValue {
                    bytes: bytes.clone(),
                    vtype: REG_BINARY,
                };
                key.set_raw_value(name, &raw).map_err(Self::map_io_err)?;
            }
            RegValue::NotPresent => unreachable!(),
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn write_reg(
        &self,
        _hive: RegHive,
        _path: &str,
        _name: &str,
        _value: &RegValue,
    ) -> Result<(), StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn delete_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<(), StoreError> {
        use winreg::enums::KEY_SET_VALUE;
        let root = Self::open_root(hive);
        let key = match root.open_subkey_with_flags(path, KEY_SET_VALUE) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Self::map_io_err(e)),
        };
        match key.delete_value(name) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Self::map_io_err(e)),
        }
    }

    #[cfg(not(windows))]
    fn delete_reg(&self, _hive: RegHive, _path: &str, _name: &str) -> Result<(), StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn list_subkeys(&self, hive: RegHive, path: &str) -> Result<Vec<String>, StoreError> {
        use winreg::enums::KEY_READ;
        let root = Self::open_root(hive);
        let key = match root.open_subkey_with_flags(path, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Self::map_io_err(e)),
        };
        let mut out = Vec::new();
        for item in key.enum_keys() {
            if let Ok(name) = item {
                out.push(name);
            }
        }
        Ok(out)
    }

    #[cfg(not(windows))]
    fn list_subkeys(&self, _hive: RegHive, _path: &str) -> Result<Vec<String>, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn list_values(&self, hive: RegHive, path: &str) -> Result<Vec<(String, RegValue)>, StoreError> {
        use winreg::enums::{KEY_READ, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ};
        let root = Self::open_root(hive);
        let key = match root.open_subkey_with_flags(path, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Self::map_io_err(e)),
        };

        let mut out = Vec::new();
        for item in key.enum_values() {
            let (name, raw) = match item {
                Ok(pair) => pair,
                Err(_) => continue,
            };
            let val = match raw.vtype {
                REG_DWORD if raw.bytes.len() == 4 => RegValue::Dword(u32::from_le_bytes([
                    raw.bytes[0],
                    raw.bytes[1],
                    raw.bytes[2],
                    raw.bytes[3],
                ])),
                REG_QWORD if raw.bytes.len() == 8 => {
                    let mut buf = [0u8; 8];
                    buf.copy_from_slice(&raw.bytes);
                    RegValue::Qword(u64::from_le_bytes(buf))
                }
                REG_SZ | REG_EXPAND_SZ => {
                    let units: Vec<u16> = raw
                        .bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                    RegValue::String(String::from_utf16_lossy(&units[..end]))
                }
                REG_BINARY => RegValue::Binary(raw.bytes),
                _ => RegValue::Binary(raw.bytes),
            };
            out.push((name, val));
        }
        out.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
        Ok(out)
    }

    #[cfg(not(windows))]
    fn list_values(
        &self,
        _hive: RegHive,
        _path: &str,
    ) -> Result<Vec<(String, RegValue)>, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn key_exists(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
        use winreg::enums::KEY_READ;
        let root = Self::open_root(hive);
        match root.open_subkey_with_flags(path, KEY_READ) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Self::map_io_err(e)),
        }
    }

    #[cfg(not(windows))]
    fn key_exists(&self, _hive: RegHive, _path: &str) -> Result<bool, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }

    #[cfg(windows)]
    fn delete_empty_key(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
        use winreg::enums::KEY_READ;
        let root = Self::open_root(hive);
        let key = match root.open_subkey_with_flags(path, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(Self::map_io_err(e)),
        };
        if key.enum_values().next().is_some() || key.enum_keys().next().is_some() {
            return Ok(false);
        }
        drop(key);
        match root.delete_subkey(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Self::map_io_err(e)),
        }
    }

    #[cfg(not(windows))]
    fn delete_empty_key(&self, _hive: RegHive, _path: &str) -> Result<bool, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsSystemStore is only available on Windows".to_string(),
        ))
    }
}
