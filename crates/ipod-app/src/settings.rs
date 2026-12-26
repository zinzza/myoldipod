//! PC에 저장해 두고 다음에 켤 때 쓰는 값.

use std::path::PathBuf;
use std::{fs, io};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 재생 막대의 음량. 0부터 1까지다.
    pub volume: f32,
    /// 아이팟에 쓰기 전에 만든 백업을 남길지.
    pub back_up: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            back_up: true,
        }
    }
}

/// 값을 저장하는 파일.
pub struct SettingsFile(PathBuf);

impl SettingsFile {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    /// 파일이 없거나 읽을 수 없으면 처음 값을 쓴다.
    pub fn load(&self) -> Settings {
        let saved = fs::read(&self.0).ok();
        let settings = saved.and_then(|json| serde_json::from_slice::<Settings>(&json).ok());
        let mut settings = settings.unwrap_or_default();
        settings.volume = settings.volume.clamp(0.0, 1.0);
        settings
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.0, serde_json::to_vec_pretty(settings)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_settings_and_survives_a_broken_file() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("inner").join("settings.json");
        let file = SettingsFile::new(path.clone());
        assert_eq!(file.load(), Settings::default());
        let changed = Settings {
            volume: 0.25,
            back_up: false,
        };
        file.save(&changed).unwrap();
        assert_eq!(file.load(), changed);
        // 전 버전이 저장한 파일에는 음량만 있다.
        fs::write(&path, r#"{"volume": 0.25}"#).unwrap();
        assert!(file.load().back_up);
        for (text, volume) in [("{", 0.8), ("{}", 0.8), (r#"{"volume": 7, "new": 1}"#, 1.0)] {
            fs::write(&path, text).unwrap();
            assert_eq!(file.load().volume, volume, "{text}");
        }
    }
}
