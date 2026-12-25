//! 앨범 표지를 MusicBrainz에서 찾고 Cover Art Archive에서 내려받는다. 둘 다 키가 필요 없다.
//!
//! 검색어(아티스트와 앨범 이름)와 프로그램 정보 말고는 아무것도 보내지 않는다.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// MusicBrainz는 프로그램 이름과 연락처를 요구한다. 다른 서버에는 이름만 일반적으로 알린다.
const MUSICBRAINZ_USER_AGENT: &str = concat!(
    "MyOldIpod/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/zinzza/myoldipod )"
);
const USER_AGENT: &str = "cover-search/0.1";
const RESULT_LIMIT: &str = "12";
/// 서버가 바쁘다고 할 때 다시 물어보는 횟수.
const RETRIES: u32 = 4;
const MAX_IMAGE_SIZE: u64 = 20 * 1024 * 1024;

pub struct CoverSearch {
    agent: ureq::Agent,
    musicbrainz: String,
    archive: String,
    /// MusicBrainz는 1초에 한 번만 요청을 받는다.
    interval: Duration,
    next_request: Mutex<Instant>,
}

/// 검색된 음반 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("표지 검색 서버에 연결하지 못했습니다. 인터넷 연결을 확인해 주세요")]
    Offline,
    #[error("표지 검색 서버가 바쁩니다. 잠시 뒤에 다시 검색해 주세요")]
    Busy,
    #[error("표지 검색 서버가 알 수 없는 응답을 보냈습니다")]
    Unexpected,
}

/// 내려받을 그림의 크기(픽셀).
#[derive(Debug, Clone, Copy)]
pub enum ImageSize {
    Small = 250,
    Large = 500,
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(rename = "release-groups", default)]
    groups: Vec<ReleaseGroup>,
}

#[derive(Deserialize)]
struct ReleaseGroup {
    id: String,
    title: String,
    #[serde(rename = "first-release-date", default)]
    date: String,
    #[serde(rename = "artist-credit", default)]
    artists: Vec<ArtistCredit>,
}

#[derive(Deserialize)]
struct ArtistCredit {
    name: String,
    #[serde(default)]
    joinphrase: String,
}

impl CoverSearch {
    pub fn online() -> Self {
        Self::new(
            "https://musicbrainz.org/ws/2",
            "https://coverartarchive.org",
            Duration::from_millis(1100),
        )
    }

    pub fn new(musicbrainz: &str, archive: &str, interval: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            musicbrainz: musicbrainz.to_owned(),
            archive: archive.to_owned(),
            interval,
            next_request: Mutex::new(Instant::now()),
        }
    }

    /// 정확한 이름부터 찾고, 없으면 조건을 조금씩 푼다.
    pub fn search(&self, artist: &str, album: &str) -> Result<Vec<Album>, SearchError> {
        for query in queries(artist, album) {
            let found = self.search_exactly(&query)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    fn search_exactly(&self, query: &str) -> Result<Vec<Album>, SearchError> {
        let url = format!("{}/release-group/", self.musicbrainz);
        for attempt in 0..RETRIES {
            if attempt > 0 {
                thread::sleep(self.interval * attempt);
            }
            self.wait_for_turn();
            let mut response = self
                .agent
                .get(&url)
                .header("User-Agent", MUSICBRAINZ_USER_AGENT)
                .query("query", query)
                .query("fmt", "json")
                .query("limit", RESULT_LIMIT)
                .call()
                .map_err(|_| SearchError::Offline)?;
            match response.status().as_u16() {
                200 => {
                    let found: SearchResponse = response
                        .body_mut()
                        .read_json()
                        .map_err(|_| SearchError::Unexpected)?;
                    return Ok(found.groups.into_iter().filter_map(to_album).collect());
                }
                429 | 503 => {}
                _ => return Err(SearchError::Unexpected),
            }
        }
        Err(SearchError::Busy)
    }

    fn wait_for_turn(&self) {
        let mut next = self.next_request.lock().unwrap_or_else(|e| e.into_inner());
        thread::sleep(next.saturating_duration_since(Instant::now()));
        *next = Instant::now() + self.interval;
    }

    /// 음반의 앞표지를 내려받는다. 표지가 없는 음반이면 `None`.
    pub fn image(&self, album: &Album, size: ImageSize) -> Result<Option<Vec<u8>>, SearchError> {
        let url = format!(
            "{}/release-group/{}/front-{}",
            self.archive, album.id, size as u32
        );
        for attempt in 0..RETRIES {
            thread::sleep(self.interval * attempt);
            let mut response = self
                .agent
                .get(&url)
                .call()
                .map_err(|_| SearchError::Offline)?;
            match response.status().as_u16() {
                200 => {
                    let body = response.body_mut().with_config().limit(MAX_IMAGE_SIZE);
                    return body
                        .read_to_vec()
                        .map(Some)
                        .map_err(|_| SearchError::Offline);
                }
                404 => return Ok(None),
                429 | 503 => {}
                _ => return Err(SearchError::Unexpected),
            }
        }
        Err(SearchError::Busy)
    }
}

fn to_album(group: ReleaseGroup) -> Option<Album> {
    // 주소에 그대로 들어가므로 형식이 다른 번호는 버린다.
    if group.id.is_empty()
        || !group
            .id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return None;
    }
    let year = group.date.get(..4).map(str::to_owned);
    let artist = group
        .artists
        .iter()
        .flat_map(|artist| [&artist.name[..], &artist.joinphrase])
        .collect();
    Some(Album {
        id: group.id,
        title: group.title,
        artist,
        year,
    })
}

/// 엄격한 것부터 느슨한 것까지의 검색어. 앞의 것에서 결과가 나오면 뒤는 쓰지 않는다.
fn queries(artist: &str, album: &str) -> Vec<String> {
    let (artist, album) = (artist.trim(), album.trim());
    let phrase = |field: &str, text: &str| {
        let text = text.replace(['\\', '"'], " ");
        format!("{field}:\"{}\"", text.trim())
    };
    let words = |field: &str, text: &str| {
        let words: Vec<_> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(|word| word.to_lowercase())
            .collect();
        (!words.is_empty()).then(|| format!("{field}:({})", words.join(" AND ")))
    };
    let mut queries = Vec::new();
    match (artist.is_empty(), album.is_empty()) {
        (true, true) => {}
        (false, true) => queries.push(phrase("artist", artist)),
        (true, false) => {
            queries.push(phrase("releasegroup", album));
            queries.extend(words("releasegroup", album));
        }
        (false, false) => {
            let by_artist = phrase("artist", artist);
            queries.push(format!("{} AND {by_artist}", phrase("releasegroup", album)));
            if let Some(album) = words("releasegroup", album) {
                queries.push(format!("{album} AND {by_artist}"));
            }
            // 아티스트 이름을 다른 언어로 적은 음반이 있다. 예: 아이유와 IU
            queries.push(phrase("releasegroup", album));
        }
    }
    queries.dedup();
    queries
}

/// 음반을 찾는 데 방해가 되는 `[Disc 1]` 같은 꼬리를 뗀다.
pub fn search_name(album: &str) -> &str {
    let trimmed = album.trim_end();
    let Some(open) = trimmed.rfind(['[', '(']) else {
        return trimmed;
    };
    let tail = trimmed[open + 1..].to_lowercase();
    let is_disc = ["disc", "disk", "cd"].iter().any(|word| {
        tail.strip_prefix(word)
            .is_some_and(|rest| rest.trim().starts_with(|c: char| c.is_ascii_digit()))
    });
    match is_disc && open > 0 {
        true => trimmed[..open].trim_end(),
        false => trimmed,
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    type Reply = (u16, Vec<u8>);

    /// 요청 경로를 받아 응답을 정하는 가짜 서버.
    pub struct FakeServer {
        pub url: String,
        pub requests: Arc<Mutex<Vec<String>>>,
        /// 요청마다 받은 `User-Agent`.
        agents: Arc<Mutex<Vec<String>>>,
    }

    impl FakeServer {
        pub fn start(reply: impl Fn(&str) -> Reply + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            let agents = Arc::new(Mutex::new(Vec::new()));
            let agent_log = agents.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let Some(Ok(first)) = lines.next() else {
                        continue;
                    };
                    let headers = lines.map_while(Result::ok);
                    for header in headers.take_while(|line| !line.is_empty()) {
                        if let Some((name, value)) = header.split_once(": ")
                            && name.eq_ignore_ascii_case("user-agent")
                        {
                            agent_log.lock().unwrap().push(value.to_owned());
                        }
                    }
                    let path = first.split(' ').nth(1).unwrap().to_owned();
                    let (status, body) = reply(&path);
                    log.lock().unwrap().push(path);
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            Self {
                url,
                requests,
                agents,
            }
        }

        pub fn search(&self) -> CoverSearch {
            CoverSearch::new(&self.url, &self.url, Duration::from_millis(1))
        }
    }

    pub const TWO_ALBUMS: &str = r#"{"count":3,"release-groups":[
        {"id":"aaaa-1","title":"First","first-release-date":"2000-05-01",
         "artist-credit":[{"name":"DJ","joinphrase":" & "},{"name":"DOC"}]},
        {"id":"bbbb-2","title":"Second"},
        {"id":"../evil","title":"Bad"}]}"#;

    #[test]
    fn finds_albums_and_images() {
        let server = FakeServer::start(|path| match path {
            "/release-group/aaaa-1/front-250" => (200, b"image".to_vec()),
            path if path.contains("/front-") => (404, vec![]),
            _ => (200, TWO_ALBUMS.into()),
        });
        let search = server.search();
        let albums = search.search("가수", "앨범").unwrap();
        assert_eq!(albums.len(), 2, "이상한 번호는 버린다");
        assert_eq!(albums[0].artist, "DJ & DOC");
        assert_eq!(albums[0].year.as_deref(), Some("2000"));
        assert_eq!(albums[1].year, None);
        let image = |album| search.image(album, ImageSize::Small).unwrap();
        assert_eq!(image(&albums[0]).as_deref(), Some(&b"image"[..]));
        assert_eq!(image(&albums[1]), None);
        let agents = server.agents.lock().unwrap();
        assert_eq!(
            agents[..],
            [MUSICBRAINZ_USER_AGENT, USER_AGENT, USER_AGENT],
            "연락처는 MusicBrainz에만 알린다"
        );
    }

    #[test]
    fn loosens_the_query_until_something_is_found() {
        let server = FakeServer::start(|path| {
            let found = !path.contains("artist");
            let body = if found { TWO_ALBUMS } else { "{}" };
            (200, body.into())
        });
        assert_eq!(server.search().search("아이유", "꽃갈피").unwrap().len(), 2);
        assert_eq!(server.requests.lock().unwrap().len(), 3);
    }

    #[test]
    fn retries_when_the_server_is_busy() {
        let count = Mutex::new(0);
        let server = FakeServer::start(move |_| {
            let mut count = count.lock().unwrap();
            *count += 1;
            match *count {
                1 | 2 => (503, vec![]),
                _ => (200, TWO_ALBUMS.into()),
            }
        });
        assert_eq!(server.search().search("a", "b").unwrap().len(), 2);

        let server = FakeServer::start(|_| (503, vec![]));
        let error = server.search().search("a", "b").unwrap_err();
        assert!(matches!(error, SearchError::Busy));
    }

    #[test]
    fn reports_connection_failures() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let search = CoverSearch::new(&url, &url, Duration::from_millis(1));
        let error = search.search("a", "b").unwrap_err();
        assert!(matches!(error, SearchError::Offline));
    }

    #[test]
    fn builds_safe_queries() {
        assert_eq!(
            queries("A \"B\"", "The Life… DOC"),
            [
                r#"releasegroup:"The Life… DOC" AND artist:"A  B""#,
                r#"releasegroup:(the AND life AND doc) AND artist:"A  B""#,
                r#"releasegroup:"The Life… DOC""#,
            ]
        );
        assert_eq!(queries("", "!!"), [r#"releasegroup:"!!""#]);
        assert!(queries(" ", "").is_empty());
    }

    #[test]
    fn drops_disc_numbers() {
        assert_eq!(search_name("Zwei OST [Disc 2]"), "Zwei OST");
        assert_eq!(search_name("Album (CD1) "), "Album");
        assert_eq!(search_name("Gold (Remastered)"), "Gold (Remastered)");
        assert_eq!(search_name("[Disc 1]"), "[Disc 1]");
    }

    /// 실제 서버에서 찾아 본다. `cargo test -p ipod-app -- --ignored --nocapture`
    #[test]
    #[ignore = "인터넷 연결이 필요하다"]
    fn finds_covers_online() {
        let search = CoverSearch::online();
        let mut found = 0;
        for (artist, album) in [
            ("DJ DOC", "The Life…DOC Blues"),
            ("ABBA", "ABBA Gold"),
            ("아이유", "꽃갈피"),
            ("Falcom", "Zwei!! ～ツヴァイ!! OST"),
            ("박고테 프로젝트", "박고테 프로젝트"),
        ] {
            let albums = match search.search(artist, album) {
                Ok(albums) => albums,
                Err(error) => {
                    println!("{artist} / {album}: {error}");
                    continue;
                }
            };
            let first = albums
                .first()
                .map(|a| format!("{} - {}", a.artist, a.title));
            let image = albums
                .iter()
                .take(3)
                .find_map(|album| search.image(album, ImageSize::Large).ok().flatten());
            let cover = image.map(|bytes| ipod_core::Cover::decode(&bytes).unwrap());
            println!("{artist} / {album}: {}개 {first:?} {cover:?}", albums.len());
            found += usize::from(cover.is_some());
        }
        assert!(found > 0);
    }
}
