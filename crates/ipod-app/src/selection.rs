//! "아이팟 곡 목록"에서 고른 곡과, 아직 아이팟에 쓰지 않은 사진.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use eframe::egui::Modifiers;
use ipod_core::{Cover, SongEntry};

use crate::queue::Art;

#[derive(Default)]
pub struct Selection {
    pub filter: String,
    pub only_without_art: bool,
    songs: BTreeSet<i64>,
    /// Shift를 누르고 고를 때 시작하는 곡.
    anchor: Option<i64>,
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
