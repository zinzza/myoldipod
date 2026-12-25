//! 고치는 중인 재생목록들. 저장하기 전에는 아이팟에 쓰지 않는다.

use std::collections::HashSet;

use ipod_core::{Playlist, PlaylistEdit, tr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// 화면에서만 쓰는 번호.
    pub key: u64,
    /// 아직 아이팟에 없으면 `None`.
    id: Option<i64>,
    pub name: String,
    pub songs: Vec<i64>,
    pub editable: bool,
}

#[derive(Default)]
pub struct Playlists {
    saved: Vec<Playlist>,
    drafts: Vec<Draft>,
    deleted: Vec<i64>,
    next_key: u64,
    pub selected: Option<u64>,
    /// 고른 재생목록에서 고른 곡의 자리.
    pub selected_song: Option<usize>,
    /// 저장한 뒤 아이팟의 목록을 다시 읽기를 기다린다.
    is_outdated: bool,
}

impl Playlists {
    pub fn drafts(&self) -> &[Draft] {
        &self.drafts
    }

    pub fn selected_mut(&mut self) -> Option<&mut Draft> {
        let selected = self.selected?;
        self.drafts.iter_mut().find(|draft| draft.key == selected)
    }

    /// 아이팟에서 읽은 목록을 반영한다. 저장하지 않은 변경은 남겨 둔다.
    pub fn load(&mut self, playlists: &[Playlist], songs: &HashSet<i64>) {
        let keep_changes = self.has_changes();
        self.saved = playlists.to_vec();
        if !keep_changes {
            self.discard_changes();
            return;
        }
        let on_ipod = |id: i64| playlists.iter().any(|playlist| playlist.id == id);
        self.deleted.retain(|&id| on_ipod(id));
        for draft in &mut self.drafts {
            draft.id = draft.id.filter(|&id| on_ipod(id));
            draft.songs.retain(|song| songs.contains(song));
        }
        for playlist in playlists {
            let known = self.deleted.contains(&playlist.id)
                || self
                    .drafts
                    .iter()
                    .any(|draft| draft.id == Some(playlist.id));
            if !known {
                let draft = self.draft_of(playlist);
                self.drafts.push(draft);
            }
        }
    }

    /// 아이팟에 있는 그대로 되돌린다. 보고 있던 목록은 그대로 고른다.
    pub fn discard_changes(&mut self) {
        let selected = self.selected_mut().cloned();
        self.is_outdated = false;
        self.deleted.clear();
        let saved = std::mem::take(&mut self.saved);
        self.drafts = saved
            .iter()
            .map(|playlist| self.draft_of(playlist))
            .collect();
        self.saved = saved;
        let same = |draft: &&Draft| {
            selected.as_ref().is_some_and(|old| match old.id {
                Some(id) => draft.id == Some(id),
                None => draft.name == old.name.trim(),
            })
        };
        let found = self.drafts.iter().find(same).or(self.drafts.first());
        self.selected = found.map(|draft| draft.key);
    }

    fn draft_of(&mut self, playlist: &Playlist) -> Draft {
        Draft {
            key: self.new_key(),
            id: Some(playlist.id),
            name: playlist.name.clone(),
            songs: playlist.songs.clone(),
            editable: playlist.editable,
        }
    }

    fn new_key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    /// 빈 재생목록을 만들어 고르고, 그 번호를 돌려준다.
    pub fn create(&mut self) -> u64 {
        let is_used = |name: &str| self.drafts.iter().any(|draft| draft.name == name);
        let base = tr!("New playlist", "새 재생목록");
        let mut name = base.to_owned();
        let mut number = 2;
        while is_used(&name) {
            name = format!("{base} {number}");
            number += 1;
        }
        let key = self.new_key();
        self.drafts.push(Draft {
            key,
            id: None,
            name,
            songs: Vec::new(),
            editable: true,
        });
        self.selected = Some(key);
        key
    }

    pub fn delete(&mut self, key: u64) {
        let Some(index) = self.drafts.iter().position(|draft| draft.key == key) else {
            return;
        };
        self.deleted.extend(self.drafts.remove(index).id);
        let next = self.drafts.get(index).or(self.drafts.last());
        self.selected = next.map(|draft| draft.key);
    }

    /// 이미 들어 있는 곡은 빼고 담는다. 재생목록의 이름과 새로 담은 곡 수를 돌려준다.
    pub fn add_songs(&mut self, key: u64, songs: &[i64]) -> Option<(String, usize)> {
        let draft = self.drafts.iter_mut().find(|draft| draft.key == key)?;
        let before = draft.songs.len();
        for song in songs {
            if !draft.songs.contains(song) {
                draft.songs.push(*song);
            }
        }
        Some((draft.name.clone(), draft.songs.len() - before))
    }

    pub fn has_changes(&self) -> bool {
        !self.edits().is_empty()
    }

    /// 아이팟에 쓸 변경.
    pub fn edits(&self) -> Vec<PlaylistEdit> {
        if self.is_outdated {
            return Vec::new();
        }
        let deleted = self.deleted.iter().map(|&id| PlaylistEdit::Delete { id });
        let changed = self.drafts.iter().filter_map(|draft| {
            let (name, songs) = (draft.name.clone(), draft.songs.clone());
            let Some(id) = draft.id else {
                return Some(PlaylistEdit::Create { name, songs });
            };
            let saved = self.saved.iter().find(|playlist| playlist.id == id)?;
            let is_same = saved.name == name && saved.songs == songs;
            (!is_same).then_some(PlaylistEdit::Update { id, name, songs })
        });
        deleted.chain(changed).collect()
    }

    /// 이름이 빈 재생목록은 저장할 수 없다.
    pub fn has_empty_name(&self) -> bool {
        self.drafts.iter().any(|draft| draft.name.trim().is_empty())
    }

    /// 변경을 아이팟에 썼다. 다음에 읽은 목록으로 모두 바꾼다.
    pub fn saved(&mut self) {
        self.is_outdated = true;
    }

    pub fn is_outdated(&self) -> bool {
        self.is_outdated
    }
}

impl Draft {
    /// 곡을 `from`에서 빼서 `to`번째 곡의 앞에 넣는다.
    pub fn move_song(&mut self, from: usize, to: usize) {
        if from < self.songs.len() && to <= self.songs.len() {
            let song = self.songs.remove(from);
            self.songs.insert(if to > from { to - 1 } else { to }, song);
        }
    }
}

#[cfg(test)]
mod tests {
    use ipod_core::Language;

    use super::*;

    const NEW_NAME: &str = "새 재생목록";

    fn playlist(id: i64, name: &str, songs: &[i64]) -> Playlist {
        Playlist {
            id,
            name: name.into(),
            songs: songs.into(),
            editable: true,
        }
    }

    #[test]
    fn collects_only_changed_playlists() {
        Language::Korean.apply();
        let songs = HashSet::from([1, 2, 3]);
        let mut playlists = Playlists::default();
        let on_ipod = [
            playlist(10, "A", &[1, 2]),
            playlist(20, "B", &[3]),
            playlist(30, "C", &[]),
        ];
        playlists.load(&on_ipod, &songs);
        assert!(!playlists.has_changes());

        let keys: Vec<_> = playlists.drafts().iter().map(|draft| draft.key).collect();
        assert_eq!(playlists.add_songs(keys[0], &[2, 3]), Some(("A".into(), 1)));
        playlists.delete(keys[1]);
        playlists.create();
        let expected = [
            PlaylistEdit::Delete { id: 20 },
            PlaylistEdit::Update {
                id: 10,
                name: "A".into(),
                songs: vec![1, 2, 3],
            },
            PlaylistEdit::Create {
                name: NEW_NAME.into(),
                songs: vec![],
            },
        ];
        assert_eq!(playlists.edits(), expected);

        // 다른 일로 목록을 다시 읽어도 변경은 남고, 사라진 곡만 빠진다.
        let mut reread = on_ipod.to_vec();
        reread.push(playlist(40, "D", &[]));
        playlists.load(&reread, &HashSet::from([1, 3]));
        let names: Vec<_> = playlists.drafts().iter().map(|draft| &draft.name).collect();
        assert_eq!(names, ["A", "C", NEW_NAME, "D"]);
        assert_eq!(playlists.drafts()[0].songs, [1, 3]);
        assert_eq!(playlists.edits().len(), 3);

        // 저장한 뒤 읽은 목록에서도 보던 재생목록을 계속 고른다.
        playlists.saved();
        assert!(!playlists.has_changes());
        let after = [playlist(10, "A", &[1, 3]), playlist(50, NEW_NAME, &[])];
        playlists.load(&after, &songs);
        assert_eq!(playlists.drafts().len(), 2);
        assert_eq!(playlists.selected_mut().unwrap().id, Some(50));
        assert!(!playlists.has_changes());
    }

    #[test]
    fn moves_songs() {
        let mut playlists = Playlists::default();
        playlists.create();
        let draft = playlists.selected_mut().unwrap();
        draft.songs = vec![1, 2, 3, 4];
        draft.move_song(0, 3);
        assert_eq!(draft.songs, [2, 3, 1, 4]);
        draft.move_song(3, 0);
        assert_eq!(draft.songs, [4, 2, 3, 1]);
        draft.move_song(1, 4);
        assert_eq!(draft.songs, [4, 3, 1, 2]);
        draft.move_song(2, 2);
        assert_eq!(draft.songs, [4, 3, 1, 2]);
    }
}
