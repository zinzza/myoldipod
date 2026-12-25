//! "아이팟 곡 목록"에서 고른 곡과, 아직 아이팟에 쓰지 않은 사진.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::Modifiers;
use ipod_core::{Cover, Listing, SongEntry};

use crate::queue::Art;

/// 목록을 놓는 기준.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Title,
    Artist,
    Album,
}

#[derive(Default)]
pub struct Selection {
    pub sort_by: SortBy,
    pub descending: bool,
    pub filter: String,
    pub only_without_art: bool,
    songs: BTreeSet<i64>,
    /// Shift를 누르고 고를 때 시작하는 곡.
    anchor: Option<i64>,
    /// 마지막으로 고른 곡. 키보드로 여기서부터 움직인다.
    cursor: Option<i64>,
    covers: BTreeMap<i64, Art>,
}

impl Selection {
    /// 지금 조건에 맞는 곡인지.
    pub fn shows(&self, song: &SongEntry) -> bool {
        if self.only_without_art && (song.has_artwork || self.covers.contains_key(&song.id)) {
            return false;
        }
        let filter = self.filter.trim().to_lowercase();
        let artist = song.artist.as_deref().unwrap_or_default();
        let album = song.album.as_deref().unwrap_or_default();
        [&song.title, artist, album]
            .iter()
            .any(|text| text.to_lowercase().contains(&filter))
    }

    /// 지금 조건에 맞는 곡들을 화면에 놓을 순서로 돌려준다.
    pub fn shown<'a>(&self, listing: &'a Listing) -> Vec<&'a SongEntry> {
        let mut songs = self.sorted(listing);
        songs.retain(|song| self.shows(song));
        songs
    }

    /// 모든 곡을 화면에 놓을 순서로 돌려준다.
    pub fn sorted<'a>(&self, listing: &'a Listing) -> Vec<&'a SongEntry> {
        let by_id = |order: &[i64]| -> Vec<&SongEntry> {
            let songs = listing.songs.iter().map(|song| (song.id, song));
            let songs: HashMap<i64, &SongEntry> = songs.collect();
            order
                .iter()
                .filter_map(|id| songs.get(id).copied())
                .collect()
        };
        let mut songs = match self.sort_by {
            SortBy::Title => listing.songs.iter().collect(),
            SortBy::Artist => by_id(&listing.by_artist),
            SortBy::Album => by_id(&listing.by_album),
        };
        if self.descending {
            songs.reverse();
        }
        songs
    }

    /// 머리글을 눌렀을 때. 같은 것을 다시 누르면 순서를 뒤집는다.
    pub fn sort(&mut self, by: SortBy) {
        self.descending = self.sort_by == by && !self.descending;
        self.sort_by = by;
    }

    pub fn contains(&self, song: i64) -> bool {
        self.songs.contains(&song)
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn ids(&self) -> Vec<i64> {
        self.songs.iter().copied().collect()
    }

    pub fn clear(&mut self) {
        self.songs.clear();
    }

    pub fn select(&mut self, songs: impl IntoIterator<Item = i64>) {
        self.songs.extend(songs);
    }

    pub fn toggle(&mut self, song: i64) {
        if !self.songs.remove(&song) {
            self.songs.insert(song);
        }
        self.anchor = Some(song);
        self.cursor = Some(song);
    }

    pub fn cursor(&self) -> Option<i64> {
        self.cursor
    }

    /// 키보드로 옮겨 간 곡을 고른다. `extend`이면 처음 고른 곡부터 이어서 고른다.
    pub fn move_to(&mut self, song: i64, extend: bool, shown: &[i64]) {
        let modifiers = match extend {
            true => Modifiers::SHIFT,
            false => Modifiers::NONE,
        };
        self.click(song, modifiers, shown);
    }

    /// 줄을 눌렀을 때. `shown`은 화면에 보이는 순서다.
    pub fn click(&mut self, song: i64, modifiers: Modifiers, shown: &[i64]) {
        let position = |id: i64| shown.iter().position(|&other| other == id);
        if modifiers.command {
            self.toggle(song);
        } else if modifiers.shift
            && let (Some(from), Some(to)) = (self.anchor.and_then(position), position(song))
        {
            self.songs = shown[from.min(to)..=from.max(to)].iter().copied().collect();
        } else {
            self.songs = BTreeSet::from([song]);
            self.anchor = Some(song);
        }
        self.cursor = Some(song);
    }

    pub fn set_cover(&mut self, songs: &[i64], art: &Art) {
        for song in songs {
            self.covers.insert(*song, art.clone());
        }
    }

    pub fn cover(&self, song: i64) -> Option<&Art> {
        self.covers.get(&song)
    }

    pub fn cover_count(&self) -> usize {
        self.covers.len()
    }

    pub fn covers(&self) -> Vec<(i64, Arc<Cover>)> {
        let covers = self.covers.iter();
        covers
            .map(|(song, art)| (*song, art.cover.clone()))
            .collect()
    }

    pub fn clear_covers(&mut self) {
        self.covers.clear();
    }

    /// 아이팟에서 사라진 곡을 잊는다.
    pub fn retain(&mut self, existing: &HashSet<i64>) {
        self.songs.retain(|song| existing.contains(song));
        self.covers.retain(|song, _| existing.contains(song));
    }
}
