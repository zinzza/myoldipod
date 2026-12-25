//! 화면과 오류에 쓰는 언어. 영어가 기본이고, Windows의 표시 언어가 한국어이면 한국어를 쓴다.

use std::sync::atomic::{AtomicBool, Ordering};

/// 언어를 직접 정할 때 쓰는 환경 변수. `en`이나 `ko`를 적는다.
pub const VARIABLE: &str = "MYOLDIPOD_LANG";

static KOREAN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Korean,
}

impl Language {
    /// 이 PC에서 쓸 언어.
    pub fn of_system() -> Self {
        let chosen = std::env::var(VARIABLE).ok();
        Self::choose(chosen.as_deref(), display_language())
    }

    /// `display`는 Windows의 언어 번호(LANGID)다.
    fn choose(chosen: Option<&str>, display: u16) -> Self {
        const PRIMARY: u16 = 0x3ff;
        const KOREAN: u16 = 0x12;
        match chosen {
            Some("ko") => Self::Korean,
            Some("en") => Self::English,
            _ if display & PRIMARY == KOREAN => Self::Korean,
            _ => Self::English,
        }
    }

    pub fn current() -> Self {
        match KOREAN.load(Ordering::Relaxed) {
            true => Self::Korean,
            false => Self::English,
        }
    }

    /// 앞으로 만드는 문구의 언어를 정한다. 프로그램을 시작할 때 한 번 부른다.
    pub fn apply(self) {
        KOREAN.store(self == Self::Korean, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn display_language() -> u16 {
    // SAFETY: 인자가 없고 언제나 부를 수 있다.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() }
}

#[cfg(not(windows))]
fn display_language() -> u16 {
    0
}

/// 지금 언어의 문구를 고른다: `tr!("Songs", "곡")`.
#[macro_export]
macro_rules! tr {
    ($english:expr, $korean:expr $(,)?) => {
        match $crate::Language::current() {
            $crate::Language::English => $english,
            $crate::Language::Korean => $korean,
        }
    };
}

/// 값이 들어가는 문구를 만든다. 두 문구 모두 변수를 `{이름}`으로 적는다.
#[macro_export]
macro_rules! trf {
    ($english:literal, $korean:literal $(,)?) => {
        $crate::tr!(format!($english), format!($korean))
    };
}

/// 영어에서 하나와 여럿을 구별한다: `1 song`, `2 songs`.
pub fn plural(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_korean_only_on_korean_windows() {
        let (korean, us, japanese) = (0x0412, 0x0409, 0x0411);
        assert_eq!(Language::choose(None, korean), Language::Korean);
        for other in [us, japanese, 0] {
            assert_eq!(Language::choose(None, other), Language::English);
        }
        assert_eq!(Language::choose(Some("en"), korean), Language::English);
        assert_eq!(Language::choose(Some("ko"), us), Language::Korean);
        assert_eq!(Language::choose(Some("??"), us), Language::English);
    }
}
