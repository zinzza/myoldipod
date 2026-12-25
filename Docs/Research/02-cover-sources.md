# 표지를 가져올 곳

2026-12-25에 음반 여덟 개를 검색하고 각 서비스의 이용 조건을 읽어 비교했다. 법률 검토는 아니다.

| 서비스 | 키 | 이용 조건 | 검색 결과 |
| --- | --- | --- | --- |
| MusicBrainz + Cover Art Archive | 필요 없음 | 1초에 한 번. 프로그램 이름과 연락처를 `User-Agent`에 적어야 한다. 그림의 저작권은 권리자에게 있다 | 유명 음반과 `아이유 꽃갈피`, `DJ DOC` 5집은 나온다. 작은 국내 음반은 없는 것이 있다 |
| iTunes Search API | 필요 없음 | 그림은 스토어 상품을 홍보하는 용도로만 쓸 수 있다. 1분에 20번쯤 | 미국 스토어에서는 많이 나오지만 한국 스토어는 음반이 나오지 않는다 |
| Deezer | 사전 승인 | 내용물을 기기에 저장할 수 없다 | 많이 나온다 |

**결정**: MusicBrainz에서 음반을 찾고 Cover Art Archive에서 앞표지를 받는다. 나머지는 표지를 아이팟에 저장하는 이 앱의 쓰임과 조건이 맞지 않는다.

- 검색할 때 아티스트와 앨범 이름만 보낸다. MusicBrainz에는 규칙대로 앱의 이름, 버전, 저장소 주소를 `User-Agent`로 함께 알리고, 그림 서버에는 알리지 않는다.
- 서버가 자주 503(바쁨)을 돌려주므로 간격을 두고 네 번까지 다시 묻는다.
- 이름이 정확히 맞는 음반부터 찾고, 없으면 조건을 푼다. `[Disc 1]` 같은 꼬리는 떼고 찾는다.
- 찾지 못하면 그림 파일을 직접 고르거나 창에 끌어다 놓는다.

참고: [MusicBrainz 요청 제한](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting), [Cover Art Archive API](https://musicbrainz.org/doc/Cover_Art_Archive/API), [iTunes Search API](https://performance-partners.apple.com/search-api), [Deezer 이용 약관](https://developers.deezer.com/termsofuse)
