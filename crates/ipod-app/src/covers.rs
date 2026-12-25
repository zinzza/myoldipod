//! 앨범 표지를 애플, Deezer, MusicBrainz에서 찾는다. 모두 키가 필요 없다.
//!
//! 애플과 Deezer는 빠르고, MusicBrainz는 느리지만 정확하고 오래된 음반이 많다.
//! 검색어(아티스트와 앨범 이름)와 프로그램 정보 말고는 아무것도 보내지 않는다.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use ipod_core::tr;
use serde::Deserialize;

/// MusicBrainz는 프로그램 이름과 연락처를 요구한다. 다른 서버에는 이름만 일반적으로 알린다.
const MUSICBRAINZ_USER_AGENT: &str = concat!(
    "MyOldIPod/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/zinzza/myoldipod )"
);
const USER_AGENT: &str = "cover-search/0.1";
const RESULT_LIMIT: &str = "12";
/// 애플 스토어의 나라. 한국 스토어에는 음악이 없고, 미국 스토어는 한글 이름으로도 찾는다.
const APPLE_STORE: &str = "US";
/// 서버가 바쁘다고 할 때 다시 물어보는 횟수.
const RETRIES: u32 = 4;
const STORE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IMAGE_SIZE: u64 = 20 * 1024 * 1024;

/// 서버들의 주소. 테스트에서는 가짜 서버로 바꾼다.
struct Servers {
    apple: String,
    deezer: String,
    musicbrainz: String,
    archive: String,
}

pub struct CoverSearch {
    agent: ureq::Agent,
    servers: Servers,
    /// MusicBrainz는 1초에 한 번만 요청을 받는다.
    interval: Duration,
    next_request: Mutex<Instant>,
}

/// 표지를 찾는 곳. 한꺼번에 묻고 답이 오는 대로 보여 준다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// 애플과 Deezer.
    Stores,
    MusicBrainz,
}

impl Source {
    pub const ALL: [Self; 2] = [Self::Stores, Self::MusicBrainz];

    /// 한꺼번에 내려받는 표지 수.
    pub fn downloads(self) -> usize {
        match self {
            Self::Stores => 8,
            Self::MusicBrainz => 4,
        }
    }
}

/// 검색된 음반 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub year: Option<String>,
    /// 표지의 주소.
    small: String,
    large: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("{}", tr!("Couldn't reach the cover search servers. Check your internet connection", "표지 검색 서버에 연결하지 못했습니다. 인터넷 연결을 확인해 주세요"))]
    Offline,
    #[error("{}", tr!("The cover search servers are busy. Try again in a moment", "표지 검색 서버가 바쁩니다. 잠시 뒤에 다시 검색해 주세요"))]
    Busy,
    #[error("{}", tr!("The cover search servers sent an unexpected answer", "표지 검색 서버가 알 수 없는 응답을 보냈습니다"))]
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

#[derive(Deserialize)]
struct AppleResponse {
    results: Vec<AppleAlbum>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleAlbum {
    artist_name: String,
    collection_name: String,
    #[serde(default)]
    release_date: String,
    artwork_url100: Option<String>,
}

#[derive(Deserialize)]
struct DeezerResponse {
    /// 요청이 너무 많으면 없다.
    data: Option<Vec<DeezerAlbum>>,
}

#[derive(Deserialize)]
struct DeezerAlbum {
    title: String,
    artist: DeezerArtist,
    cover_medium: Option<String>,
    cover_big: Option<String>,
}

#[derive(Deserialize)]
struct DeezerArtist {
    name: String,
}

impl CoverSearch {
    pub fn online() -> Self {
        let servers = Servers {
            apple: "https://itunes.apple.com".into(),
            deezer: "https://api.deezer.com".into(),
            musicbrainz: "https://musicbrainz.org/ws/2".into(),
            archive: "https://coverartarchive.org".into(),
        };
        Self::new(servers, Duration::from_millis(1100))
    }

    fn new(servers: Servers, interval: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            servers,
            interval,
            next_request: Mutex::new(Instant::now()),
        }
    }

    pub fn search(
        &self,
        source: Source,
        artist: &str,
        album: &str,
    ) -> Result<Vec<Album>, SearchError> {
        match source {
            Source::Stores => self.search_stores(artist, album),
            Source::MusicBrainz => self.search_musicbrainz(artist, album),
        }
    }

    /// 애플과 Deezer에 함께 묻고, 찾는 이름과 비슷한 것부터 놓는다. 한쪽만 답해도 된다.
    fn search_stores(&self, artist: &str, album: &str) -> Result<Vec<Album>, SearchError> {
        let words = format!("{} {}", artist.trim(), album.trim());
        let words = words.trim();
        let (apple, deezer) = thread::scope(|scope| {
            let apple = scope.spawn(|| self.search_apple(words));
            let deezer = self.search_deezer(words);
            (apple.join().unwrap_or(Err(SearchError::Unexpected)), deezer)
        });
        let mut albums = match (apple, deezer) {
            (Ok(apple), Ok(deezer)) => [apple, deezer].concat(),
            (Ok(albums), Err(_)) | (Err(_), Ok(albums)) => albums,
            (Err(error), Err(_)) => return Err(error),
        };
        albums.sort_by_key(|found| {
            let title = 2 * u8::from(is_similar(&found.title, album));
            std::cmp::Reverse(title + u8::from(is_similar(&found.artist, artist)))
        });
        Ok(albums)
    }

    fn search_apple(&self, words: &str) -> Result<Vec<Album>, SearchError> {
        let request = self
            .agent
            .get(format!("{}/search", self.servers.apple))
            .query("term", words)
            .query("media", "music")
            .query("entity", "album")
            .query("country", APPLE_STORE)
            .query("limit", RESULT_LIMIT);
        let found: AppleResponse = ask_store(request)?;
        let albums = found.results.into_iter().filter_map(|album| {
            let artwork = album.artwork_url100?;
            // 주소의 크기 부분을 바꾸면 다른 크기를 준다.
            let sized = |side: u32| artwork.replace("/100x100bb.", &format!("/{side}x{side}bb."));
            Some(Album {
                title: album.collection_name,
                artist: album.artist_name,
                year: album.release_date.get(..4).map(str::to_owned),
                small: sized(ImageSize::Small as u32),
                large: sized(ImageSize::Large as u32),
            })
        });
        Ok(albums.collect())
    }

    fn search_deezer(&self, words: &str) -> Result<Vec<Album>, SearchError> {
        let request = self
            .agent
            .get(format!("{}/search/album", self.servers.deezer))
            .query("q", words)
            .query("limit", RESULT_LIMIT);
        let found: DeezerResponse = ask_store(request)?;
        let albums = found.data.ok_or(SearchError::Busy)?.into_iter();
        let albums = albums.filter_map(|album| {
            Some(Album {
                title: album.title,
                artist: album.artist.name,
                year: None,
                // 표지가 없는 음반은 주소의 그림 번호가 비어 있다.
                small: album.cover_medium.filter(|url| !url.contains("/cover//"))?,
                large: album.cover_big?,
            })
        });
        Ok(albums.collect())
    }

    /// 정확한 이름부터 찾고, 없으면 조건을 조금씩 푼다.
    fn search_musicbrainz(&self, artist: &str, album: &str) -> Result<Vec<Album>, SearchError> {
        for query in queries(artist, album) {
            let found = self.search_exactly(&query)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    fn search_exactly(&self, query: &str) -> Result<Vec<Album>, SearchError> {
        let url = format!("{}/release-group/", self.servers.musicbrainz);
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
                    let groups = found.groups.into_iter();
                    return Ok(groups
                        .filter_map(|group| to_album(group, &self.servers.archive))
                        .collect());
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
        let url = match size {
            ImageSize::Small => &album.small,
            ImageSize::Large => &album.large,
        };
        for attempt in 0..RETRIES {
            thread::sleep(self.interval * attempt);
            let mut response = self
                .agent
                .get(url)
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

/// 빠르게 답하는 서버에 한 번만 묻는다.
fn ask_store<T: serde::de::DeserializeOwned>(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
) -> Result<T, SearchError> {
    let request = request.config().timeout_global(Some(STORE_TIMEOUT)).build();
    let mut response = request.call().map_err(|_| SearchError::Offline)?;
    match response.status().as_u16() {
        200 => response
            .body_mut()
            .read_json()
            .map_err(|_| SearchError::Unexpected),
        // 애플은 요청이 많으면 403으로 답한다.
        403 | 429 | 503 => Err(SearchError::Busy),
        _ => Err(SearchError::Unexpected),
    }
}

/// 기호와 대소문자를 무시하고 한쪽이 다른 쪽을 포함하는지.
fn is_similar(a: &str, b: &str) -> bool {
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// 브라우저로 열 구글 이미지 검색의 주소.
pub fn google_images(artist: &str, album: &str) -> String {
    let words = [artist.trim(), album.trim(), tr!("album cover", "앨범 표지")];
    let words: Vec<_> = words.into_iter().filter(|word| !word.is_empty()).collect();
    let encoded: String = words
        .join(" ")
        .bytes()
        .map(|byte| match byte {
            b' ' => "+".to_owned(),
            byte if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
            byte => format!("%{byte:02X}"),
        })
        .collect();
    format!("https://www.google.com/search?udm=2&q={encoded}")
}

fn to_album(group: ReleaseGroup, archive: &str) -> Option<Album> {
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
    let image = |size: ImageSize| {
        let size = size as u32;
        format!("{archive}/release-group/{}/front-{size}", group.id)
    };
    Some(Album {
        small: image(ImageSize::Small),
        large: image(ImageSize::Large),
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
    use std::net::{TcpListener, TcpStream};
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
        pub fn start(reply: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            let agents = Arc::new(Mutex::new(Vec::new()));
            let agent_log = agents.clone();
            let reply = Arc::new(reply);
            thread::spawn(move || {
                for stream in listener.incoming().map_while(Result::ok) {
                    let (log, agent_log, reply) = (log.clone(), agent_log.clone(), reply.clone());
                    thread::spawn(move || answer(stream, &log, &agent_log, &*reply));
                }
            });
            Self {
                url,
                requests,
                agents,
            }
        }

        pub fn search(&self) -> CoverSearch {
            search_at(&self.url)
        }
    }

    fn answer(
        mut stream: TcpStream,
        log: &Mutex<Vec<String>>,
        agents: &Mutex<Vec<String>>,
        reply: &dyn Fn(&str) -> Reply,
    ) {
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let Some(Ok(first)) = lines.next() else {
            return;
        };
        let headers = lines.map_while(Result::ok);
        for header in headers.take_while(|line| !line.is_empty()) {
            if let Some((name, value)) = header.split_once(": ")
                && name.eq_ignore_ascii_case("user-agent")
            {
                agents.lock().unwrap().push(value.to_owned());
            }
        }
        let path = first.split(' ').nth(1).unwrap().to_owned();
        log.lock().unwrap().push(path.clone());
        let (status, body) = reply(&path);
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    }

    fn search_at(url: &str) -> CoverSearch {
        let servers = Servers {
            apple: format!("{url}/apple"),
            deezer: format!("{url}/deezer"),
            musicbrainz: url.to_owned(),
            archive: url.to_owned(),
        };
        CoverSearch::new(servers, Duration::from_millis(1))
    }

    /// 애플이 보내는 꼴의 답. 표지는 `<url>/art/250x250bb.jpg`에 있다.
    pub fn apple_album(url: &str, artist: &str, title: &str) -> String {
        format!(
            r#"{{"results":[
                {{"artistName":"{artist}","collectionName":"{title}",
                  "releaseDate":"1996-05-01T07:00:00Z","artworkUrl100":"{url}/art/100x100bb.jpg"}},
                {{"artistName":"X","collectionName":"No cover"}}]}}"#
        )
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
        let albums = search.search(Source::MusicBrainz, "가수", "앨범").unwrap();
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
        assert_eq!(
            server
                .search()
                .search(Source::MusicBrainz, "아이유", "꽃갈피")
                .unwrap()
                .len(),
            2
        );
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
        assert_eq!(
            server
                .search()
                .search(Source::MusicBrainz, "a", "b")
                .unwrap()
                .len(),
            2
        );

        let server = FakeServer::start(|_| (503, vec![]));
        let error = server
            .search()
            .search(Source::MusicBrainz, "a", "b")
            .unwrap_err();
        assert!(matches!(error, SearchError::Busy));
    }

    #[test]
    fn reports_connection_failures() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        for source in Source::ALL {
            let error = search_at(&url).search(source, "a", "b").unwrap_err();
            assert!(matches!(error, SearchError::Offline));
        }
    }

    #[test]
    fn combines_the_stores() {
        const DEEZER: &str = r#"{"data":[
            {"title":"The Life... DOC Blues","artist":{"name":"DJ DOC"},
             "cover_medium":"http://d/250.jpg","cover_big":"http://d/500.jpg"},
            {"title":"No cover","artist":{"name":"X"},
             "cover_medium":"http://d/cover//250.jpg","cover_big":"http://d/cover//500.jpg"}]}"#;
        let server = FakeServer::start(|path| match path {
            path if path.starts_with("/apple") => {
                (200, apple_album("http://a", "Other", "Something").into())
            }
            _ => (200, DEEZER.into()),
        });
        let find = |server: &FakeServer| {
            let search = server.search();
            search.search(Source::Stores, "DJ DOC", "The Life…DOC Blues")
        };
        let albums = find(&server).unwrap();
        let titles: Vec<_> = albums.iter().map(|album| &album.title[..]).collect();
        assert_eq!(
            titles,
            ["The Life... DOC Blues", "Something"],
            "비슷한 것부터"
        );
        assert_eq!(albums[0].large, "http://d/500.jpg");
        assert_eq!(albums[1].small, "http://a/art/250x250bb.jpg");
        assert_eq!(albums[1].large, "http://a/art/500x500bb.jpg");
        assert_eq!(albums[1].year.as_deref(), Some("1996"));
        let agents = server.agents.lock().unwrap();
        assert_eq!(agents[..], [USER_AGENT, USER_AGENT]);

        // 한쪽이 바빠도 다른 쪽의 결과를 쓴다.
        let server = FakeServer::start(|path| match path.starts_with("/apple") {
            true => (403, vec![]),
            false => (200, DEEZER.into()),
        });
        assert_eq!(find(&server).unwrap().len(), 1);
        let server = FakeServer::start(|path| match path.starts_with("/apple") {
            true => (403, vec![]),
            false => (200, r#"{"error":{"code":4}}"#.into()),
        });
        assert!(matches!(find(&server), Err(SearchError::Busy)));
    }

    #[test]
    fn builds_a_google_address() {
        ipod_core::Language::Korean.apply();
        assert_eq!(
            google_images(" A&B ", ""),
            "https://www.google.com/search?udm=2&q=A%26B+%EC%95%A8%EB%B2%94+%ED%91%9C%EC%A7%80"
        );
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
            for source in Source::ALL {
                let started = Instant::now();
                let albums = match search.search(source, artist, album) {
                    Ok(albums) => albums,
                    Err(error) => {
                        println!("{artist} / {album} {source:?}: {error}");
                        continue;
                    }
                };
                let answered = started.elapsed();
                let first = albums.first();
                let first = first.map(|a| format!("{} - {}", a.artist, a.title));
                let mut images = albums.iter().take(3);
                let image =
                    images.find_map(|album| search.image(album, ImageSize::Large).ok().flatten());
                let cover = image.map(|bytes| ipod_core::Cover::decode(&bytes).unwrap());
                println!(
                    "{artist} / {album} {source:?}: {answered:.1?}, {}개 {first:?} {cover:?} {:.1?}",
                    albums.len(),
                    started.elapsed()
                );
                found += usize::from(cover.is_some());
            }
        }
        assert!(found > 0);
    }
}
