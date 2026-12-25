//! iTunes가 기기에 적는 정렬 순서를 따라 한다.
//!
//! 실제 기기의 곡 순서에서 확인한 규칙: 앞쪽의 문장 부호와 관사는 빼고, 공백 → 문장 부호 →
//! 숫자 → 영문 → 한글 등의 순이며 대소문자는 구분하지 않는다. Windows의 단어 정렬처럼 하이픈과
//! 아포스트로피는 없는 것으로 친다. 숫자로 시작하는 이름만은 맨 뒤로
//! 보낸다. 한글의 위치는 장르 이름 하나로만 확인했다.

/// 문장 부호끼리의 순서. 유니코드 기본 정렬 순서와 같다.
const PUNCTUATION: &str = "_,;:!?.\"()[]{}@*/\\&#%`^+<=>|~$";

/// `sort_title` 같은 열에 적는 정렬용 이름.
pub(crate) fn sort_name(name: &str) -> &str {
    let name = name.trim();
    let stripped = name.trim_start_matches(|c: char| !c.is_alphanumeric());
    let stripped = ["the ", "an ", "a "]
        .iter()
        .find_map(|article| {
            let (head, rest) = stripped.split_at_checked(article.len())?;
            head.eq_ignore_ascii_case(article)
                .then(|| rest.trim_start())
        })
        .unwrap_or(stripped);
    if stripped.is_empty() { name } else { stripped }
}

/// 정렬용 이름을 비교할 때 쓰는 값.
pub(crate) fn sort_key(sort_name: &str) -> (bool, Vec<(u8, u32)>) {
    let starts_with_digit = sort_name.starts_with(char::is_numeric);
    let key = sort_name
        .chars()
        .filter(|c| !matches!(c, '-' | '\'' | '’'))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            c if c.is_whitespace() => (0, 0),
            c if c.is_numeric() => (2, c as u32),
            c if c.is_ascii_alphabetic() => (3, c as u32),
            c if c.is_alphabetic() => (4, c as u32),
            c => match PUNCTUATION.find(c) {
                Some(position) => (1, position as u32),
                None => (1, 0x100 + c as u32),
            },
        })
        .collect();
    (starts_with_digit, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_articles_and_leading_punctuation() {
        assert_eq!(sort_name("The Ventures"), "Ventures");
        assert_eq!(
            sort_name("(They Long To Be) Close To You"),
            "They Long To Be) Close To You"
        );
        assert_eq!(sort_name("Theme"), "Theme");
        assert_eq!(sort_name("한글 제목"), "한글 제목");
        assert_eq!(sort_name("???"), "???");
        assert_eq!(sort_name("The "), "The");
    }

    #[test]
    fn orders_like_the_device() {
        let ordered = [
            "Kristen Bell & Idina Menzel",
            "Kristen Bell & Santino Fontana",
            "Kristen Bell, Agatha Lee Monn & Katie Lopez",
        ];
        // 공백이 쉼표보다 앞선다.
        assert!(ordered.is_sorted_by_key(|name| sort_key(name)));
        let ordered = [
            "Paul and Paula",
            "paul anka",
            "Zoo",
            "가나다",
            "하늘",
            "01. A",
            "9. B",
        ];
        assert!(ordered.is_sorted_by_key(|name| sort_key(name)));
        assert!(sort_key("15. 2 colors") < sort_key("15. Does"));
        // 하이픈을 무시하므로 CH가 CM보다 앞선다.
        assert!(sort_key("Chiquitita") < sort_key("C-Movie"));
        assert_eq!(sort_key("MY WAY"), sort_key("My Way"));
    }
}
